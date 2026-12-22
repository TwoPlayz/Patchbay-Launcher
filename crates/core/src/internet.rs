//! The sites a mod connects to. It names them in its manifest, players see them before they install it,
//! and Patchbay connects it to nothing else.

/// Names that lead to this computer or to others at home, not to the internet.
const LOCAL_NAMES: &[&str] = &[
    "localhost",
    "local",
    "lan",
    "home",
    "internal",
    "home.arpa",
    "test",
    "onion",
];

pub const MAX_HOSTS: usize = 10;

/// Whether this is the exact name of a site, such as `api.twitch.tv`, written in the only way that
/// counts: what mods ask for is compared letter by letter.
pub fn check_host(host: &str) -> Result<(), String> {
    let refused = |reason: &str| Err(format!("`{host}` is not the name of a site: {reason}"));
    if host.contains('/') {
        return refused("write only the name, without `https://` and without what follows it");
    }
    if host.contains('*') {
        return refused("`*` is not possible, list every site");
    }
    if host.contains(':') {
        return refused("it has a `:`, but ports and addresses of computers are not possible");
    }
    if host.chars().any(|c| c.is_ascii_uppercase()) {
        return refused("write it in lower case");
    }
    if !host
        .bytes()
        .all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.'))
    {
        return refused("only the letters a to z, digits, `-` and `.` are possible");
    }
    if host.len() > 253 {
        return refused("it is longer than 253 characters");
    }
    let is_label = |label: &str| {
        (1..=63).contains(&label.len()) && !label.starts_with('-') && !label.ends_with('-')
    };
    if !host.split('.').all(is_label) {
        return refused("each part between the dots has 1 to 63 characters and no `-` at its ends");
    }
    let is_local = |name: &&str| {
        host.strip_suffix(*name)
            .is_some_and(|rest| rest.is_empty() || rest.ends_with('.'))
    };
    if LOCAL_NAMES.iter().any(is_local) {
        return refused("it leads to a computer nearby and not to the internet");
    }
    let Some((_, last)) = host.rsplit_once('.') else {
        return refused("a dot is missing, as in `example.org`");
    };
    // Also `0x7f.0x1` is the address of a computer.
    if !last.starts_with(|c: char| c.is_ascii_lowercase()) {
        return refused("addresses made of numbers are not possible");
    }
    Ok(())
}

/// One sentence for players. `None` if a mod does not use the internet.
pub fn describe(hosts: &[String]) -> Option<String> {
    (!hosts.is_empty()).then(|| format!("It connects to {}.", list(hosts)))
}

/// `a, b and c`
pub fn list(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [one] => one.clone(),
        [others @ .., last] => format!("{} and {last}", others.join(", ")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_exact_names_of_sites_are_possible() {
        let long = format!("{}.org", "a".repeat(63));
        for good in [
            "irc-ws.chat.twitch.tv",
            "api.twitch.tv",
            "a.b",
            "1.2.example",
            "xn--p1ai.xn--p1ai",
            "mylocalhost.org",
            "test.org",
            &long,
        ] {
            assert_eq!(check_host(good), Ok(()), "{good}");
        }
        let too_long = format!("{}org", "abcdefg.".repeat(32));
        let long_part = format!("{}.org", "a".repeat(64));
        let written_differently = [
            "https://a.org",
            "wss://a.org",
            "a.org/x",
            "a.org:443",
            "me@a.org",
            "*.a.org",
            "*",
            "A.org",
            "a_b.org",
            "a b.org",
            "\u{fc}.org",
            "a.org?x",
            "a.org#x",
            "a.org\\x",
            "a%2eorg",
        ];
        let no_names = [
            "", ".", "org", "example.", ".org", "a..org", "-a.org", "a-.org", "a.org-", "a.org.",
        ];
        let numbers = [
            "1.2.3.4",
            "127.1",
            "2130706433",
            "0x7f.0x1",
            "a.1",
            "[::1]",
            "::1",
        ];
        let nearby = [
            "localhost",
            "x.localhost",
            "nas.local",
            "router.lan",
            "pc.home",
            "db.internal",
            "x.home.arpa",
            "home.arpa",
            "a.test",
            "a.onion",
        ];
        let long = [&*too_long, &*long_part];
        for bad in [
            &written_differently[..],
            &no_names,
            &numbers,
            &nearby,
            &long,
        ]
        .concat()
        {
            let problem = check_host(bad).expect_err(bad);
            let start = format!("`{bad}` is not the name of a site: ");
            assert!(problem.starts_with(&start), "{problem}");
        }
    }

    #[test]
    fn players_read_a_sentence() {
        let sentence = |names: &[&str]| {
            let names: Vec<String> = names.iter().map(|&name| name.into()).collect();
            describe(&names)
        };
        assert_eq!(sentence(&[]), None);
        assert_eq!(sentence(&["a.org"]).unwrap(), "It connects to a.org.");
        assert_eq!(
            sentence(&["a.org", "b.org"]).unwrap(),
            "It connects to a.org and b.org."
        );
        assert_eq!(
            sentence(&["a.org", "b.org", "c.org"]).unwrap(),
            "It connects to a.org, b.org and c.org."
        );
    }
}
