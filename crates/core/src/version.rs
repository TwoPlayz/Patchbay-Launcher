//! Versions and version requirements.
//!
//! Versions are strict Semantic Versioning. Requirements look like Cargo's or npm's, but every part
//! needs an operator: a bare `1.2` means "compatible" in one ecosystem and "exactly" in another, so
//! we refuse it instead of picking a meaning.

use pubgrub::Ranges;
use semver::Prerelease;
use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;
use std::str::FromStr;

pub use semver::Version;

/// Longest requirement we accept; real ones have about ten characters.
const MAX_LENGTH: usize = 100;

pub fn parse_version(text: &str) -> Result<Version, String> {
    let version = Version::parse(text).map_err(|_| {
        // "1.2" and "v1.2.0" are the usual mistakes, and it is clear what was meant.
        let plain = text.strip_prefix(['v', 'V', '=']).unwrap_or(text).trim();
        let numbers: Vec<_> = plain.split('.').collect();
        let numeric = numbers.iter().all(|part| {
            let digits = part.bytes().all(|b| b.is_ascii_digit());
            !part.is_empty() && digits && (*part == "0" || !part.starts_with('0'))
        });
        if numeric && numbers.len() <= 3 {
            let full = [numbers.as_slice(), &["0", "0"]].concat()[..3].join(".");
            format!("`{text}` is not a version; write `{full}`")
        } else {
            format!("`{text}` is not a version; a version has three numbers, like `1.2.0`")
        }
    })?;
    if !version.build.is_empty() {
        return Err(format!(
            "`{text}` contains build metadata; leave out everything from the `+`"
        ));
    }
    Ok(version)
}

/// Which versions of another mod, or of Patchbay, are acceptable.
///
/// An upper bound without pre-release label also excludes the pre-releases of that version:
/// `<2` does not accept `2.0.0-beta.1`.
#[derive(Clone, PartialEq, Eq)]
pub struct Requirement {
    text: String,
    range: Ranges<Version>,
    /// Versions whose pre-releases the author asked for by naming one.
    prereleases: Vec<(u64, u64, u64)>,
}

impl Requirement {
    /// `*`
    pub fn any() -> Self {
        Self {
            text: "*".to_owned(),
            range: Ranges::full(),
            prereleases: Vec::new(),
        }
    }

    pub fn exact(version: &Version) -> Self {
        Self::from_str(&format!("={version}")).expect("a version makes a valid requirement")
    }

    pub fn matches(&self, version: &Version) -> bool {
        self.range.contains(version)
    }

    pub fn range(&self) -> &Ranges<Version> {
        &self.range
    }

    /// Whether the requirement itself names a pre-release of this version. Others are never
    /// chosen on their own.
    pub fn asks_for_prerelease(&self, version: &Version) -> bool {
        self.prereleases
            .contains(&(version.major, version.minor, version.patch))
    }
}

impl FromStr for Requirement {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        let text = text.trim();
        if text == "*" {
            return Ok(Self::any());
        }
        if text.is_empty() || text.len() > MAX_LENGTH {
            return Err("write a requirement like `>=1.2, <2`, or `*` for any version".to_owned());
        }
        let mut range = Ranges::full();
        let mut prereleases = Vec::new();
        let mut parts = Vec::new();
        for part in text.split(',') {
            let comparator = Comparator::parse(part.trim())?;
            range = range.intersection(&comparator.range());
            if !comparator.version.pre.is_empty() {
                let Version {
                    major,
                    minor,
                    patch,
                    ..
                } = comparator.version;
                prereleases.push((major, minor, patch));
            }
            parts.push(comparator.text);
        }
        if range.is_empty() {
            return Err(format!("no version can satisfy `{text}`"));
        }
        Ok(Self {
            text: parts.join(", "),
            range,
            prereleases,
        })
    }
}

/// One `>=1.2`.
struct Comparator {
    operator: char,
    /// Missing numbers are zero.
    version: Version,
    /// How many numbers were written, 1 to 3.
    given: usize,
    /// In canonical form, without spaces.
    text: String,
}

impl Comparator {
    fn parse(part: &str) -> Result<Self, String> {
        let digit = part
            .find(|c: char| c.is_ascii_digit())
            .unwrap_or(part.len());
        let (operator, number) = (part[..digit].trim(), &part[digit..]);
        let operator_char = match operator {
            // `G` stands for "greater or equal"; the others are their own sign.
            ">=" => 'G',
            "<" => '<',
            "=" | "==" => '=',
            "^" => '^',
            "~" => '~',
            "" if !number.is_empty() => {
                return Err(format!(
                    "`{part}` has no operator; write `^{number}` for compatible versions or \
                     `={number}` for exactly this one"
                ));
            }
            ">" | "<=" => {
                let other = if operator == ">" { ">=" } else { "<" };
                return Err(match following(number) {
                    Some(next) => format!(
                        "`{operator}` is not supported; write `{other}{next}` instead of `{part}`"
                    ),
                    None => format!(
                        "`{operator}` is not supported; write `{other}` and the version after it"
                    ),
                });
            }
            _ => {
                return Err(format!(
                    "`{part}` is not a requirement; use `>=`, `<`, `=`, `^` or `~` and a version"
                ));
            }
        };
        let given = number
            .split(['-', '+'])
            .next()
            .unwrap_or("")
            .split('.')
            .count();
        let full = match given {
            1 | 2 if number.contains(['-', '+']) => None,
            1 => Some(format!("{number}.0.0")),
            2 => Some(format!("{number}.0")),
            _ => Some(number.to_owned()),
        };
        let version = full
            .and_then(|full| Version::parse(&full).ok())
            .filter(|version| version.build.is_empty())
            // Leaves room for "the next version" below.
            .filter(|version| version.major.max(version.minor).max(version.patch) < u64::MAX)
            .ok_or_else(|| format!("`{number}` in `{part}` is not a version"))?;
        let sign = if operator == "==" { "=" } else { operator };
        Ok(Self {
            operator: operator_char,
            version,
            given,
            text: format!("{sign}{number}"),
        })
    }

    fn range(&self) -> Ranges<Version> {
        let Version {
            major,
            minor,
            patch,
            ..
        } = self.version;
        let from = |end: Version| Ranges::between(self.version.clone(), end);
        let next_major = || first(major + 1, 0, 0);
        let next_minor = || first(major, minor + 1, 0);
        let next_patch = || first(major, minor, patch + 1);
        match self.operator {
            'G' => Ranges::higher_than(self.version.clone()),
            '<' if self.version.pre.is_empty() => {
                Ranges::strictly_lower_than(first(major, minor, patch))
            }
            '<' => Ranges::strictly_lower_than(self.version.clone()),
            '=' if self.given == 1 => from(next_major()),
            '=' if self.given == 2 => from(next_minor()),
            '=' => Ranges::singleton(self.version.clone()),
            '~' if self.given == 1 => from(next_major()),
            '~' => from(next_minor()),
            // `^`: up to the next change of the first number that is not zero.
            _ if major > 0 || self.given == 1 => from(next_major()),
            _ if minor > 0 || self.given == 2 => from(next_minor()),
            _ => from(next_patch()),
        }
    }
}

/// What comes after `1.2` with as many numbers: `1.3`.
fn following(number: &str) -> Option<String> {
    let mut numbers: Vec<u64> = number
        .split('.')
        .map(|part| part.parse().ok())
        .collect::<Option<_>>()?;
    let last = numbers.last_mut()?;
    *last = last.checked_add(1)?;
    let numbers: Vec<String> = numbers.iter().map(u64::to_string).collect();
    (numbers.len() <= 3).then(|| numbers.join("."))
}

/// The lowest version with these numbers: below it, no pre-release of it is included.
fn first(major: u64, minor: u64, patch: u64) -> Version {
    let pre = Prerelease::new("0").expect("`0` is a valid pre-release label");
    Version {
        pre,
        ..Version::new(major, minor, patch)
    }
}

impl fmt::Display for Requirement {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text)
    }
}

impl fmt::Debug for Requirement {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Requirement({})", self.text)
    }
}

impl Serialize for Requirement {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.text)
    }
}

impl<'de> Deserialize<'de> for Requirement {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer)?
            .parse()
            .map_err(D::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn version(text: &str) -> Version {
        parse_version(text).unwrap()
    }

    fn check(requirement: &str, accepted: &[&str], refused: &[&str]) {
        let parsed: Requirement = requirement.parse().unwrap();
        for text in accepted {
            assert!(
                parsed.matches(&version(text)),
                "{requirement} should accept {text}"
            );
        }
        for text in refused {
            assert!(
                !parsed.matches(&version(text)),
                "{requirement} should refuse {text}"
            );
        }
    }

    #[test]
    fn operators_mean_what_the_documentation_says() {
        check(
            ">=1.0, <2",
            &["1.0.0", "1.9.9"],
            &["0.9.9", "2.0.0", "2.0.0-beta", "1.0.0-rc.1"],
        );
        check(">=0.3", &["0.3.0", "9.0.0"], &["0.2.9", "0.3.0-a"]);
        check("^1.2", &["1.2.0", "1.99.0"], &["1.1.9", "2.0.0", "2.0.0-a"]);
        check("^0.2.3", &["0.2.3", "0.2.9"], &["0.3.0", "0.2.2"]);
        check("^0.0.3", &["0.0.3"], &["0.0.4", "0.0.2"]);
        check("^0", &["0.0.1", "0.9.0"], &["1.0.0"]);
        check("^0.0", &["0.0.1"], &["0.1.0"]);
        check("~1.2.3", &["1.2.3", "1.2.9"], &["1.3.0", "1.2.2"]);
        check("~1", &["1.0.0", "1.9.0"], &["2.0.0"]);
        check("=1.2.3", &["1.2.3"], &["1.2.4", "1.2.3-a"]);
        check("=1.2", &["1.2.0", "1.2.9"], &["1.3.0"]);
        check("*", &["0.0.1", "1.0.0-beta"], &[]);
        check(
            ">=1.0.0-beta.2",
            &["1.0.0-beta.3", "1.0.0"],
            &["1.0.0-beta.1"],
        );
        check(">=1.0.0-a, <1.0.0-c", &["1.0.0-b"], &["1.0.0-c", "1.0.0"]);
    }

    #[test]
    fn a_bare_version_is_refused_with_a_hint() {
        let error = "1.2".parse::<Requirement>().unwrap_err();
        assert!(
            error.contains("`^1.2`") && error.contains("`=1.2`"),
            "{error}"
        );
        for (bad, good) in [
            ("<=0.1.0", "`<0.1.1`"),
            ("<=1.2", "`<1.3`"),
            (">1.2.0", "`>=1.2.1`"),
            ("<=1.0.0-b", "the version after it"),
        ] {
            let error = bad.parse::<Requirement>().unwrap_err();
            assert!(error.contains(good), "it means the same: {error}");
        }
        for bad in [
            "",
            ">1.0",
            "<=2",
            "=>1",
            ">=",
            ">=1.x",
            "^1.2-beta",
            ">=1,",
            "||",
            ">=1 <2",
        ] {
            assert!(bad.parse::<Requirement>().is_err(), "{bad}");
        }
    }

    #[test]
    fn an_impossible_requirement_is_refused() {
        let error = ">=2, <1".parse::<Requirement>().unwrap_err();
        assert!(error.contains("no version"), "{error}");
    }

    #[test]
    fn the_text_is_kept_in_one_form() {
        assert_eq!(
            "  >= 1.0 ,<2 ".parse::<Requirement>().unwrap().to_string(),
            ">=1.0, <2"
        );
        let huge = format!("^{}.0.0", u64::MAX);
        assert!(
            huge.parse::<Requirement>().is_err(),
            "the next version could not be written"
        );
    }

    #[test]
    fn versions_are_strict() {
        assert_eq!(version("1.2.0-beta.1").to_string(), "1.2.0-beta.1");
        assert!(parse_version("1.2").unwrap_err().contains("`1.2.0`"));
        assert!(parse_version("v1.2.3").unwrap_err().contains("`1.2.3`"));
        assert!(
            parse_version("1.2.0+5")
                .unwrap_err()
                .contains("build metadata")
        );
        for bad in ["", "1", "01.2.3", "1.2.3.4", "latest", "1.2.x", "-1.0.0"] {
            assert!(parse_version(bad).is_err(), "{bad}");
        }
    }
}
