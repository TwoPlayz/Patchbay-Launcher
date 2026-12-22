//! A small web server for trying a registry out. It listens on this computer only.

use patchbay_core::diagnostic::{Diagnostic, codes};
use patchbay_core::package::check_path;
use std::fs::File;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

/// No browser or client sends more than this before the empty line.
const MAX_HEAD: u64 = 16 << 10;

pub struct Server {
    listener: TcpListener,
    site: Arc<Path>,
    address: SocketAddr,
}

impl Server {
    /// `site` is the folder with `v1`. Port 0 picks a free one.
    pub fn bind(site: PathBuf, port: u16) -> Result<Self, Diagnostic> {
        let fail = |error: io::Error| {
            let problem = format!("port {port} cannot be used: {error}");
            Diagnostic::new(&codes::REGISTRY_ADDRESS, problem)
                .help("choose another one with `--port`")
        };
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port)).map_err(fail)?;
        let address = listener.local_addr().map_err(fail)?;
        Ok(Self {
            listener,
            site: site.into(),
            address,
        })
    }

    /// What players and `verify` use.
    pub fn url(&self) -> String {
        format!("http://{}/{}", self.address, crate::VERSION_FOLDER)
    }

    /// Answers requests until the program ends.
    pub fn run(&self) {
        for stream in self.listener.incoming().flatten() {
            let site = self.site.clone();
            // A client that goes away in the middle is not our problem.
            std::thread::spawn(move || drop(answer(stream, &site)));
        }
    }
}

fn answer(mut stream: TcpStream, site: &Path) -> io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(10)))?;
    let mut head = BufReader::new((&stream).take(MAX_HEAD));
    let mut request = String::new();
    head.read_line(&mut request)?;
    let mut line = String::new();
    while head.read_line(&mut line)? > 2 {
        line.clear();
    }

    let mut words = request.split_whitespace();
    let (method, path) = (words.next().unwrap_or(""), words.next().unwrap_or(""));
    let file = path
        .strip_prefix('/')
        .map(|path| path.split('?').next().unwrap_or(""))
        // Nothing next to it: people keep keys in all kinds of places.
        .filter(|path| {
            check_path(path).is_ok() && path.split('/').next() == Some(crate::VERSION_FOLDER)
        })
        .and_then(|path| File::open(site.join(path)).ok())
        .filter(|file| file.metadata().is_ok_and(|data| data.is_file()));
    let (status, file) = match (method, file) {
        ("GET" | "HEAD", Some(file)) => ("200 OK", Some(file)),
        ("GET" | "HEAD", None) => ("404 Not Found", None),
        _ => ("405 Method Not Allowed", None),
    };
    let length = file
        .as_ref()
        .map_or(Ok(0), |file| file.metadata().map(|data| data.len()))?;
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Length: {length}\r\nContent-Type: {}\r\n\
         X-Content-Type-Options: nosniff\r\nCache-Control: no-cache\r\nConnection: close\r\n\r\n",
        content_type(path)
    )?;
    if let Some(mut file) = file.filter(|_| method == "GET") {
        io::copy(&mut file, &mut stream)?;
    }
    // Windows throws away what the client has not read yet if a connection just disappears.
    stream.shutdown(Shutdown::Write)?;
    io::copy(&mut (&stream).take(MAX_HEAD), &mut io::sink()).map(drop)
}

fn content_type(path: &str) -> &'static str {
    match path.rsplit_once('.').map(|(_, extension)| extension) {
        Some("json") => "application/json",
        Some("png") => "image/png",
        Some("md" | "sig") => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}
