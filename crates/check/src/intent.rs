//! Was a mod made to do harm, or does it only break the rules?
//!
//! The sandbox refuses both, so nothing here decides what may run. It decides what the website says to
//! the person who uploads: "change this", or "no". So only things count that have no honest use in a mod
//! for a game. Whoever hides them better is still refused, just without being accused.

use crate::subject::Mod;
use patchbay_clr::{Assembly, Operand};
use patchbay_core::diagnostic::{Code, Diagnostic, codes};

/// Functions of Windows that put code into other programs, or make it crash on purpose.
const INJECTION: &[&str] = &[
    "CreateRemoteThread",
    "CreateRemoteThreadEx",
    "NtCreateThreadEx",
    "NtRaiseHardError",
    "NtUnmapViewOfSection",
    "RtlCreateUserThread",
    "RtlSetProcessIsCritical",
    "ZwUnmapViewOfSection",
];

struct Sign {
    /// In lower case and with `\`. All of them have to be there.
    texts: &'static [&'static str],
    /// In one and the same text of the code.
    together: bool,
    /// Completes "the mod ...".
    what: &'static str,
}

const PASSWORDS: &str = "looks for the passwords or wallets that other programs keep";
const PROTECTION: &str = "switches off the protection of Windows or deletes its backups";
const HIDDEN: &str = "hands a hidden command to PowerShell";

const SIGNS: &[Sign] = &[
    sign(&["\\user data\\", "login data"], false, PASSWORDS),
    sign(&["\\local storage\\leveldb"], false, PASSWORDS),
    sign(&["key4.db", "logins.json"], false, PASSWORDS),
    sign(&["cookies.sqlite"], false, PASSWORDS),
    sign(&["wallet.dat"], false, PASSWORDS),
    sign(&["add-mppreference", "-exclusion"], true, PROTECTION),
    sign(&["set-mppreference", "-disable"], true, PROTECTION),
    sign(&["disableantispyware"], false, PROTECTION),
    sign(&["vssadmin", "delete shadows"], false, PROTECTION),
    sign(
        &["software\\microsoft\\windows\\currentversion\\run"],
        false,
        "starts itself together with Windows",
    ),
    sign(&["powershell", "-encodedcommand"], true, HIDDEN),
    sign(&["powershell", "-enc "], true, HIDDEN),
    sign(&["powershell", "downloadstring("], true, HIDDEN),
];

const fn sign(texts: &'static [&'static str], together: bool, what: &'static str) -> Sign {
    Sign {
        texts,
        together,
        what,
    }
}

/// What only a harmful mod does, as ends of the sentence "the mod ...". `problems` is what the check
/// found: a mod that stays in the sandbox can say whatever it wants.
pub fn signs_of_harm(subject: &Mod, problems: &[Diagnostic]) -> Vec<String> {
    let ways_out: [&Code; 5] = [
        &codes::OUTSIDE_FILES,
        &codes::OUTSIDE_NETWORK,
        &codes::OUTSIDE_NATIVE,
        &codes::OUTSIDE_DYNAMIC,
        &codes::OUTSIDE_PROCESS,
    ];
    let leads_out = |problem: &Diagnostic| problem.is_error() && ways_out.contains(&problem.code);
    if !problems.iter().any(leads_out) {
        return Vec::new();
    }
    let mut found: Vec<String> = Vec::new();
    let mut texts = Vec::new();
    for dll in &subject.dlls {
        for import in dll.assembly.methods().filter_map(|method| method.pinvoke()) {
            let name = import.entry_point;
            if INJECTION
                .iter()
                .any(|known| known.eq_ignore_ascii_case(name))
            {
                found.push(format!("uses `{name}`, which attacks other programs"));
            }
        }
        texts.extend(texts_of(&dll.assembly));
    }
    for sign in SIGNS {
        let has_all = |among: &[String]| {
            let is_there = |wanted: &&str| among.iter().any(|text| text.contains(*wanted));
            sign.texts.iter().all(is_there)
        };
        let is_found = if sign.together {
            texts.iter().any(|text| has_all(std::slice::from_ref(text)))
        } else {
            has_all(&texts)
        };
        if is_found {
            found.push(sign.what.to_owned());
        }
    }
    found.sort();
    found.dedup();
    found
}

/// All texts in the code, in lower case and with `\`.
fn texts_of(assembly: &Assembly) -> Vec<String> {
    let bodies = assembly
        .methods()
        .filter_map(|method| method.body().ok().flatten());
    let tokens = bodies.flat_map(|body| {
        body.instructions
            .into_iter()
            .filter_map(|instruction| match instruction.operand {
                Operand::String(token) => Some(token),
                _ => None,
            })
    });
    tokens
        .filter_map(|token| assembly.user_string(token))
        .map(|text| text.to_lowercase().replace('/', "\\"))
        .collect()
}
