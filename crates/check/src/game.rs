//! The game as mods see it, and the way back from there to the index.
//!
//! A mod names the types and members of `StageTour.dll`, whose names and signatures `patchbay-bindgen`
//! made up from those of the game. Instead of repeating its rules, the checker looks at the very
//! assembly it generates: a member exists exactly if the mod could be compiled against it.

use patchbay_bindgen::{GameMember, game_member, game_type, generate};
use patchbay_clr::{Assembly, Constant, Method, Token, TypeDef, Value};
use patchbay_core::diagnostic::{Diagnostic, codes};
use patchbay_core::{Home, files};
use patchbay_gameapi::{GameApi, MethodDef, TypeId};

/// One build of the game. Making it takes a few seconds, so keep it for all mods.
pub struct Game {
    api: GameApi,
    bindings: Assembly,
}

/// A method in the index: position in `GameApi::types` and in `TypeDef::methods`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct GameMethod {
    pub ty: TypeId,
    pub index: u32,
}

impl Game {
    /// Generates the bindings in memory.
    pub fn new(api: GameApi) -> Result<Self, Diagnostic> {
        let bindings = generate(&api).map_err(|error| {
            Diagnostic::new(
                &codes::INDEX_FAILED,
                format!("the index of the game cannot be used: {error}"),
            )
        })?;
        Self::with_bindings(api, bindings.dll)
    }

    /// Uses an existing `StageTour.dll`, which saves most of the time.
    pub fn with_bindings(api: GameApi, dll: Vec<u8>) -> Result<Self, Diagnostic> {
        let unusable = |problem: String| {
            Diagnostic::new(
                &codes::BINDINGS_MISSING,
                format!("StageTour.dll cannot be used: {problem}"),
            )
            .help("run `patchbay bindings` to create it again")
        };
        let bindings = Assembly::parse(dll).map_err(|error| unusable(error.to_string()))?;
        let expected = [&api.build.game_assembly, &api.build.metadata]
            .map(|hash| Value::string(hash.as_str()));
        let is_for_build = bindings.attributes(Token::ASSEMBLY).any(|attribute| {
            attribute
                .type_name()
                .is_ok_and(|name| &*name.name == "Patchbay.Interop.GameBuildAttribute")
                && attribute
                    .values()
                    .is_ok_and(|values| values.positional == expected)
        });
        if !is_for_build {
            return Err(unusable(
                "it belongs to another build of the game".to_owned(),
            ));
        }
        Ok(Self { api, bindings })
    }

    /// Reads index and bindings of an installed build. `build` is [`Build::id`](patchbay_gameapi::Build::id).
    pub fn read(home: &Home, build: &str) -> Result<Self, Diagnostic> {
        let index = home.game_index(build);
        let api = GameApi::from_bytes(&files::read(&index)?).map_err(|error| {
            Diagnostic::new(
                &codes::BINDINGS_MISSING,
                format!("{} cannot be used: {error}", index.display()),
            )
            .help("run `patchbay bindings` to create it again")
        })?;
        Self::with_bindings(api, files::read(&home.bindings(build))?)
    }

    pub fn api(&self) -> &GameApi {
        &self.api
    }

    /// `StageTour.dll`
    pub fn bindings(&self) -> &Assembly {
        &self.bindings
    }

    pub(crate) fn origin(&self, ty: &TypeDef) -> Option<TypeId> {
        game_type(&self.api, ty)
    }

    /// `None` for what only the bindings have.
    pub(crate) fn member(&self, method: &Method) -> Option<GameMember> {
        game_member(&self.bindings, method)
    }

    /// The method of the game a method of the bindings calls.
    pub(crate) fn method(&self, method: &Method) -> Option<GameMethod> {
        match self.member(method)? {
            GameMember::Method(index) => Some(GameMethod {
                ty: self.origin(&method.declaring_type())?,
                index,
            }),
            GameMember::Field(_) => None,
        }
    }

    pub(crate) fn method_def(&self, method: GameMethod) -> &MethodDef {
        &self.api.ty(method.ty).methods[method.index as usize]
    }

    /// What the game calls the member behind a method of the bindings. A field has the names of its
    /// accessors, `get_X` and `set_X`, as a property would.
    pub(crate) fn original_name(&self, method: &Method) -> Option<String> {
        let def = self.api.ty(self.origin(&method.declaring_type())?);
        Some(match self.member(method)? {
            GameMember::Method(index) => self
                .api
                .text(def.methods.get(index as usize)?.name)
                .to_owned(),
            GameMember::Field(index) => {
                let name = self.api.text(def.fields.get(index as usize)?.name);
                format!(
                    "{}{name}",
                    if method.name().starts_with("set_") {
                        "set_"
                    } else {
                        "get_"
                    }
                )
            }
        })
    }
}

/// The name in the game's metadata, if it differs from the C# name.
pub(crate) fn original_name(method: &Method) -> Option<String> {
    let attribute = method.attributes().find(|attribute| {
        attribute
            .type_name()
            .is_ok_and(|name| &*name.name == "Patchbay.Interop.OriginalNameAttribute")
    })?;
    match attribute.values().ok()?.positional.as_slice() {
        [Value::Constant(Constant::String(name))] => Some(name.clone()),
        _ => None,
    }
}
