//! People copy the examples of `patchbay explain`, so the game must have what they name.
//!
//! Needs `.dev/index.pbapi`, see `end_to_end.rs`.

use patchbay_core::diagnostic::{ALL, codes};
use patchbay_gameapi::GameApi;
use std::path::Path;

/// The texts between `start` and `end`.
fn between<'a>(text: &'a str, start: &'a str, end: char) -> impl Iterator<Item = &'a str> {
    text.split(start)
        .skip(1)
        .filter_map(move |rest| rest.split_once(end).map(|(found, _)| found))
}

#[test]
fn examples_name_methods_of_the_game() {
    let index = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.dev/index.pbapi");
    let Ok(api) = GameApi::read(&index) else {
        println!("skipped: there is no {}", index.display());
        return;
    };
    let name = |id: u32| api.strings[id as usize].as_str();
    let has_type = |wanted: &str| api.types.iter().any(|ty| name(ty.name) == wanted);
    let has_method = |wanted: &str, method: &str| {
        let mut types = api.types.iter().filter(|ty| name(ty.name) == wanted);
        types.any(|ty| ty.methods.iter().any(|known| name(known.name) == method))
    };
    let mut wrong = Vec::new();
    // These two show names the game does not have, and `X` is no name.
    let about_missing = [&codes::TYPE_MISSING, &codes::MEMBER_MISSING];
    for code in ALL.iter().filter(|code| !about_missing.contains(code)) {
        let is_keyword = |ty: &&str| ty.starts_with(char::is_lowercase) || *ty == "X";
        for ty in between(code.explanation, "typeof(", ')').filter(|ty| !is_keyword(ty)) {
            if !has_type(ty) {
                wrong.push(format!("{}: {ty}", code.id));
            }
        }
        for path in between(code.explanation, "nameof(", ')') {
            let (ty, method) = path.split_once('.').unwrap();
            if ty != "X" && !has_method(ty, method) {
                wrong.push(format!("{}: {path}", code.id));
            }
        }
    }
    assert!(wrong.is_empty(), "the game has no {}", wrong.join(", "));
}
