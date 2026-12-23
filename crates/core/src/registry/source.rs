//! Where the bytes of a registry come from. Sources only transport; [`super::Client`] decides what
//! to believe.

use crate::diagnostic::{Diagnostic, codes};
use crate::files::{self, access_error};
use crate::package::check_path;
use crate::task::Task;
use std::fs::File;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;
use ureq::{Body, http::Response};

pub struct Fetch<'a> {
    /// Path below `/v1/`, or a complete https address.
    pub location: &'a str,
    /// From an earlier reply; the server then may answer "not modified".
    pub etag: Option<&'a str>,
    /// More bytes than this are an error.
    pub limit: u64,
    /// For the progress display.
    pub what: &'a str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reply {
    NotModified,
    /// The content was written to the output.
    Found {
        etag: Option<String>,
    },
}

pub trait Source: Send + Sync {
    /// Writes the content to `out`. On an error, `out` may have received a part of it.
    fn get(&self, fetch: &Fetch, out: &mut dyn Write, task: Task) -> Result<Reply, Diagnostic>;
}

/// Accepts an https address, http on this computer, or the path of a local folder.
pub fn open_source(location: &str) -> Result<Box<dyn Source>, Diagnostic> {
    if location.contains("://") {
        Ok(Box::new(HttpSource::new(location)?))
    } else {
        Ok(Box::new(FolderSource::new(Path::new(location))?))
    }
}

/// A registry in a folder, for tests, for maintainers, and for use without a network.
pub struct FolderSource {
    folder: PathBuf,
}

impl FolderSource {
    /// The folder that contains `root.json`.
    pub fn new(folder: &Path) -> Result<Self, Diagnostic> {
        if folder.is_absolute() && folder.is_dir() {
            Ok(Self {
                folder: folder.to_owned(),
            })
        } else {
            Err(Diagnostic::new(
                &codes::REGISTRY_ADDRESS,
                format!("{} is not the full path of a folder", folder.display()),
            ))
        }
    }
}

impl Source for FolderSource {
    fn get(&self, fetch: &Fetch, out: &mut dyn Write, task: Task) -> Result<Reply, Diagnostic> {
        check_path(fetch.location)
            .map_err(|problem| Diagnostic::new(&codes::REGISTRY_ADDRESS, problem))?;
        let path = self.folder.join(fetch.location);
        let mut file = File::open(&path).map_err(|error| {
            Diagnostic::new(
                &codes::REGISTRY_UNREACHABLE,
                format!("the registry has no readable {}: {error}", path.display()),
            )
        })?;
        let total = file.metadata().map(|data| data.len()).ok();
        transfer(&mut file, out, fetch, total, task, |error| {
            access_error("read", &path, &error)
        })?;
        Ok(Reply::Found { etag: None })
    }
}

pub struct HttpSource {
    /// Ends with `/`.
    base: String,
    agent: ureq::Agent,
    /// Decides which hosts may be asked, also if a server sends us on. Without it all may.
    is_allowed: Option<fn(&str) -> bool>,
}

const REDIRECTS: u32 = 5;

impl HttpSource {
    pub fn new(base: &str) -> Result<Self, Diagnostic> {
        Self::with(base, None)
    }

    /// Asks only hosts that `is_allowed` knows, wherever a server sends us.
    pub fn only(base: &str, is_allowed: fn(&str) -> bool) -> Result<Self, Diagnostic> {
        Self::with(base, Some(is_allowed))
    }

    fn with(base: &str, is_allowed: Option<fn(&str) -> bool>) -> Result<Self, Diagnostic> {
        let secure = check_address(base)?;
        // Otherwise every stop is looked at before it is asked, see `call`.
        let is_followed = secure && is_allowed.is_none();
        let config = ureq::Agent::config_builder()
            // Also holds for redirects: https never leads to http, and a local test server
            // cannot send us anywhere.
            .https_only(secure)
            .max_redirects(if is_followed { REDIRECTS } else { 0 })
            .user_agent(concat!("Patchbay/", env!("CARGO_PKG_VERSION")))
            .timeout_connect(Some(Duration::from_secs(15)))
            .timeout_recv_response(Some(Duration::from_secs(30)))
            // A slow connection may take its time, one that is silent may not.
            .timeout_per_read(Some(Duration::from_secs(30)))
            .build();
        let base = format!("{}/", base.trim_end_matches('/'));
        Ok(Self {
            base,
            agent: config.into(),
            is_allowed,
        })
    }

    fn call(&self, address: &str, etag: Option<&str>) -> Result<Response<Body>, String> {
        let mut address = address.to_owned();
        for _ in 0..=REDIRECTS {
            if let Some(is_allowed) = self.is_allowed
                && !split_address(&address).is_ok_and(|(_, host)| is_allowed(host))
            {
                return Err(format!("it leads to {address}"));
            }
            let mut request = self.agent.get(&address);
            if let Some(etag) = etag {
                request = request.header("If-None-Match", etag);
            }
            let response = request.call().map_err(|error| error.to_string())?;
            let is_elsewhere = matches!(response.status().as_u16(), 301 | 302 | 303 | 307 | 308);
            let next = response.headers().get("Location");
            let next = next.and_then(|next| next.to_str().ok()).map(str::to_owned);
            match next.filter(|_| is_elsewhere && self.is_allowed.is_some()) {
                Some(next) => address = next,
                None => return Ok(response),
            }
        }
        Err("it leads from one address to the next".to_owned())
    }

    fn address(&self, location: &str) -> Result<String, Diagnostic> {
        if location.contains("://") {
            if !location.starts_with(&self.base) && !check_address(location)? {
                return Err(refused(location));
            }
            return Ok(location.to_owned());
        }
        let plain = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b'/');
        if check_path(location).is_err() || !location.bytes().all(plain) {
            return Err(refused(location));
        }
        Ok(format!("{}{location}", self.base))
    }
}

impl Source for HttpSource {
    fn get(&self, fetch: &Fetch, out: &mut dyn Write, task: Task) -> Result<Reply, Diagnostic> {
        let address = self.address(fetch.location)?;
        let unreachable = |problem: String| {
            Diagnostic::new(
                &codes::REGISTRY_UNREACHABLE,
                format!("cannot download {address}: {problem}"),
            )
        };
        task.step(fetch.what, 0, None)?;
        let mut response = self.call(&address, fetch.etag).map_err(unreachable)?;
        match response.status().as_u16() {
            200 => {}
            304 if fetch.etag.is_some() => return Ok(Reply::NotModified),
            status => return Err(unreachable(format!("the server answered {status}"))),
        }
        let etag = response
            .headers()
            .get("ETag")
            .and_then(|etag| etag.to_str().ok());
        let etag = etag.map(str::to_owned);
        let total = response.body().content_length();
        let mut body = response.body_mut().as_reader();
        transfer(&mut body, out, fetch, total, task, |error| {
            unreachable(error.to_string())
        })?;
        Ok(Reply::Found { etag })
    }
}

/// Copies at most `limit` bytes, whatever the server announced.
fn transfer(
    from: &mut dyn Read,
    out: &mut dyn Write,
    fetch: &Fetch,
    total: Option<u64>,
    task: Task,
    fail: impl Fn(io::Error) -> Diagnostic,
) -> Result<(), Diagnostic> {
    let too_large = || {
        Diagnostic::new(
            &codes::REGISTRY_TOO_LARGE,
            format!("{} is larger than {} bytes", fetch.location, fetch.limit),
        )
    };
    if total.is_some_and(|total| total > fetch.limit) {
        return Err(too_large());
    }
    let step = |done| {
        if done > fetch.limit {
            Err(too_large())
        } else {
            task.step(fetch.what, done, total)
        }
    };
    files::copy(from, out, step, fail).map(|_| ())
}

fn refused(address: &str) -> Diagnostic {
    Diagnostic::new(
        &codes::REGISTRY_ADDRESS,
        format!("`{address}` is not an address Patchbay may use"),
    )
    .help("use an https address, http on this computer, or the full path of a folder")
}

/// Returns whether the address is https; the only other thing allowed is http to this computer.
fn check_address(address: &str) -> Result<bool, Diagnostic> {
    split_address(address).map(|(is_https, _)| is_https)
}

/// Also returns the host.
fn split_address(address: &str) -> Result<(bool, &str), Diagnostic> {
    let (scheme, rest) = address.split_once("://").ok_or_else(|| refused(address))?;
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let (host, port) = match authority.rsplit_once(':') {
        // The last colon of a bare IPv6 address belongs to the address.
        Some((host, port)) if !port.ends_with(']') => (host, port),
        _ => (authority, "0"),
    };
    let plain = |b: u8| b.is_ascii_graphic() && !matches!(b, b'@' | b'\\' | b'"' | b'<' | b'>');
    let valid = !host.is_empty()
        && address.bytes().all(plain)
        && !port.is_empty()
        && port.bytes().all(|b| b.is_ascii_digit());
    match scheme {
        "https" if valid => Ok((true, host)),
        "http" if valid && matches!(host, "localhost" | "127.0.0.1" | "[::1]") => Ok((false, host)),
        _ => Err(refused(address)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_https_and_this_computer_are_allowed() {
        for good in [
            "https://mods.example/v1",
            "https://mods.example:8443/v1/",
            "https://[2001::1]/",
        ] {
            assert!(check_address(good).unwrap(), "{good}");
        }
        for local in [
            "http://localhost:8000/v1/",
            "http://127.0.0.1/",
            "http://[::1]:80/v1",
        ] {
            assert!(!check_address(local).unwrap(), "{local}");
        }
        for bad in [
            "http://mods.example/v1/",
            "http://localhost.evil.example/",
            "http://localhost:80@evil.example/",
            "http://localhost:80.evil.example/",
            "ftp://localhost/",
            "file:///C:/x",
            "https://",
            "https://a b/",
        ] {
            assert_eq!(check_address(bad).unwrap_err().code.id, "PB5108", "{bad}");
        }
    }

    #[test]
    fn locations_stay_inside_the_registry() {
        let http = HttpSource::new("http://localhost:1/v1").unwrap();
        assert_eq!(
            http.address("mods/a.b.json").unwrap(),
            "http://localhost:1/v1/mods/a.b.json"
        );
        assert!(http.address("https://cdn.example/x").is_ok());
        for bad in [
            "../secret",
            "/etc",
            "a?b",
            "http://localhost:2/x",
            "mods/%2e%2e/x",
        ] {
            assert!(http.address(bad).is_err(), "{bad}");
        }
    }
}
