//! Do the patches fit the methods they name? The same rules as when the game starts
//! (`Patchbay.Runtime/PatchBinder.cs` and `PatchCompiler.cs`), but before that and with places.

use crate::flow::Flow;
use crate::game::{GameMethod, original_name};
use crate::references::{describe, is_wrapper, similar_type};
use crate::report::{Place, Report};
use crate::types::{self, Sig, Ty, display, display_all, short_name, without_kind};
use crate::world::{Origin, Resolved, World};
use patchbay_bindgen::GameMember;
use patchbay_clr::{
    Attribute, Constant, Method, ReflectionName, Token, Type, TypeDef, TypeName, Value,
};
use patchbay_core::diagnostic::{Code, Diagnostic, codes};
use patchbay_gameapi::{TypeKind, flags};

/// `CallState` of the runtime has 64 slots, three of which it needs itself.
const MAX_PARAMETERS: usize = 61;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Before,
    After,
    Replace,
}

impl Kind {
    /// As in the attribute.
    pub fn name(self) -> &'static str {
        match self {
            Self::Before => "Before",
            Self::After => "After",
            Self::Replace => "Replace",
        }
    }
}

/// A patch whose target exists.
pub struct Patch {
    pub place: Place,
    pub kind: Kind,
    pub target: GameMethod,
    /// The target in the bindings.
    pub binding: Token,
    /// `Type.Method` there.
    pub method: String,
    /// It can do more than watch: replace or skip the method, or change its values.
    pub can_change: bool,
    /// Names of the values it gets.
    pub sees: Vec<String>,
}

impl Patch {
    /// Without the type.
    pub fn method_name(&self) -> &str {
        let start = if self.method.ends_with("..ctor") {
            self.method.len() - 5
        } else {
            self.method.rfind('.').map_or(0, |at| at + 1)
        };
        &self.method[start..]
    }
}

/// Checks every patch and returns those with a target.
pub fn check(world: &World, report: &mut Report) -> Vec<Patch> {
    let mut patches = Vec::new();
    for (index, dll) in world.subject.dlls.iter().enumerate() {
        let flow = Flow::new(world, &dll.assembly);
        for method in dll.assembly.methods() {
            let place = Place {
                dll: index,
                owner: method.token(),
                offset: 0,
            };
            for attribute in method.attributes() {
                let Some(kind) = kind(world, &attribute) else {
                    continue;
                };
                if index > 0 {
                    let message = format!("the patch in the library `{}` has no effect", dll.path);
                    let problem = Diagnostic::new(&codes::PATCH_ATTRIBUTE, message).help(format!(
                        "move it to the main DLL, `{}`",
                        world.subject.dlls[0].path
                    ));
                    report.add_at_attribute(problem, place, kind.name(), "");
                    continue;
                }
                let mut check = Check {
                    world,
                    report,
                    flow: &flow,
                    place,
                    kind,
                    patch: method,
                    target: String::new(),
                };
                if let Some(patch) = check.attribute(&attribute) {
                    patches.push(patch);
                }
            }
        }
    }
    patches
}

fn kind(world: &World, attribute: &Attribute) -> Option<Kind> {
    let name = attribute.type_name().ok()?;
    [Kind::Before, Kind::After, Kind::Replace]
        .into_iter()
        .find(|kind| world.is_patchbay(&name, &format!("Patchbay.{}Attribute", kind.name())))
}

struct Check<'a, 'r, 'p> {
    world: &'r World<'a>,
    report: &'r mut Report<'p>,
    flow: &'r Flow<'r, 'a>,
    place: Place,
    kind: Kind,
    patch: Method<'a>,
    /// Name of the target as the attribute gives it.
    target: String,
}

impl<'a> Check<'a, '_, '_> {
    /// Reports something about the attribute.
    fn fail(&mut self, code: &'static Code, message: String, help: &str) {
        let mut problem = Diagnostic::new(code, message);
        if !help.is_empty() {
            problem = problem.help(help);
        }
        self.add(problem);
    }

    fn add(&mut self, problem: Diagnostic) {
        self.report
            .add_at_attribute(problem, self.place, self.kind.name(), &self.target);
    }

    fn attribute(&mut self, attribute: &Attribute) -> Option<Patch> {
        let values = attribute
            .values()
            .map(|values| values.positional)
            .unwrap_or_default();
        let (Some(Value::Type(ty)), Some(name)) =
            (values.first(), values.get(1).and_then(Value::as_str))
        else {
            self.fail(
                &codes::PATCH_ATTRIBUTE,
                format!("[{}] needs a type and the name of a method", self.kind.name()),
                "write it like [After(typeof(LoadingScreen), nameof(LoadingScreen.UpdateStatusText))]",
            );
            return None;
        };
        self.target = name.to_owned();
        let wanted = match values.get(2) {
            None | Some(Value::Constant(Constant::Null)) => None,
            Some(Value::Array(types)) => {
                let types: Option<Vec<Ty>> = types
                    .iter()
                    .map(|ty| match ty {
                        Value::Type(text) => self.named_type(&ReflectionName::parse(text).ok()?),
                        _ => None,
                    })
                    .collect();
                match types {
                    Some(types) => Some(types),
                    None => {
                        let message = "a parameter type in the attribute is null or cannot be read"
                            .to_owned();
                        self.fail(
                            &codes::PATCH_ATTRIBUTE,
                            message,
                            "use typeof(...) for every parameter",
                        );
                        return None;
                    }
                }
            }
            Some(_) => None,
        };

        if !self.patch.is_static() {
            let message = format!("the patch `{}` is not static", self.patch.name());
            self.fail(
                &codes::PATCH_NOT_STATIC,
                message,
                "add `static`; the patched object is the parameter `self`",
            );
        }
        let is_generic = |assembly: &patchbay_clr::Assembly| {
            assembly.generic_params(self.patch.token()).next().is_some()
                || assembly
                    .generic_params(self.patch.declaring_type().token())
                    .next()
                    .is_some()
        };
        if is_generic(&self.world.subject.dlls[self.place.dll].assembly) {
            let message = format!("the patch `{}` is generic", self.patch.name());
            let help = "remove the type parameters of the method and of the class around it";
            self.fail(&codes::PATCH_GENERIC_METHOD, message, help);
        }

        let ty = self.target_type(ty)?;
        let method = self.target_method(ty, wanted.as_deref())?;
        self.check_code(ty, method)?;
        let target = self.world.game.method(&method)?;
        self.check_signature(ty, method, target);
        let assembly = &self.world.subject.dlls[self.place.dll].assembly;
        let signature = assembly.name_method(&self.patch.signature().ok()?);
        let names = param_names(&self.patch, signature.params.len());
        Some(Patch {
            place: self.place,
            kind: self.kind,
            target,
            binding: method.token(),
            method: format!("{}.{}", short_name(ty.full_name()), method.name()),
            can_change: self.kind == Kind::Replace
                || signature.ret != Type::Void
                || names
                    .iter()
                    .zip(&signature.params)
                    .any(|(name, ty)| self.can_write(name, ty)),
            sees: names.iter().map(|name| (*name).to_owned()).collect(),
        })
    }

    /// Whether the patch can give a parameter another value in the game.
    fn can_write(&self, name: &str, ty: &Ty) -> bool {
        let Type::ByRef(target) = ty.unmodified() else {
            return false;
        };
        // The runtime stores such an object again after the patch, whatever the keyword is.
        self.keyword(name) != "in" || self.flow.is_struct_of_game(target)
    }

    /// `in` or `ref`, for a parameter with one of them.
    fn keyword(&self, name: &str) -> &'static str {
        let is_read_only = self
            .patch
            .params()
            .filter(|param| param.name() == name)
            .any(|param| {
                param.attributes().any(|attribute| {
                    attribute.type_name().is_ok_and(|name| {
                        // The second is for `ref readonly`.
                        ["IsReadOnlyAttribute", "RequiresLocationAttribute"]
                            .iter()
                            .any(|known| {
                                name.name.strip_prefix("System.Runtime.CompilerServices.")
                                    == Some(known)
                            })
                    })
                })
            });
        if is_read_only { "in" } else { "ref" }
    }

    fn target_type(&mut self, text: &str) -> Option<TypeDef<'a>> {
        let parsed = ReflectionName::parse(text).ok();
        let Some(parsed) = parsed.filter(|name| name.suffixes.is_empty()) else {
            let message = format!("`{text}` is not a type of the game");
            self.fail(
                &codes::PATCH_TARGET_OUTSIDE,
                message,
                "name the class that declares the method",
            );
            return None;
        };
        let name = self.with_assembly(&parsed.ty);
        let short = short_name(&name.name);
        let ty = match self.world.resolve(&name) {
            Resolved::Defined(Origin::Game(_), ty) => ty,
            Resolved::NoType(Origin::Game(bindings)) => {
                let written = name.name.replace('+', ".");
                let mut problem = Diagnostic::new(
                    &codes::TYPE_MISSING,
                    format!("the game has no type `{written}`"),
                );
                if let Some(similar) = similar_type(bindings, &name.name) {
                    problem =
                        problem.help(format!("did you mean `{}`?", similar.replace('+', ".")));
                }
                self.add(problem);
                return None;
            }
            _ => {
                let message =
                    format!("`{short}` is not a type of the game, so it cannot be patched");
                self.fail(
                    &codes::PATCH_TARGET_OUTSIDE,
                    message,
                    "only methods in StageTour.dll can be patched",
                );
                return None;
            }
        };
        // Whether open, `List_1<>`, or with arguments, `List_1<int>`.
        if self
            .world
            .game
            .bindings()
            .generic_params(ty.token())
            .next()
            .is_some()
        {
            let message = format!("`{short}` is generic, so its methods cannot be patched");
            self.fail(
                &codes::PATCH_TARGET_GENERIC,
                message,
                "patch a method that is not generic and calls this one",
            );
            return None;
        }
        Some(ty)
    }

    fn target_method(&mut self, ty: TypeDef<'a>, wanted: Option<&[Ty]>) -> Option<Method<'a>> {
        let short = short_name(ty.full_name());
        let name = self.target.clone();
        let named = self.methods_named(ty, &name);
        if named.is_empty() {
            let problem = self.missing_method(ty, &short, &name);
            self.add(problem);
            return None;
        }
        let fits = |method: &Method, wanted: &[Ty]| {
            let params = self.signature(method).params;
            params.len() == wanted.len()
                && params.iter().zip(wanted).all(|(param, wanted)| {
                    without_kind(&self.world.canonical(plain(param)))
                        == without_kind(&self.world.canonical(wanted))
                })
        };
        let found: Vec<Method> = match wanted {
            Some(wanted) => named
                .iter()
                .copied()
                .filter(|method| fits(method, wanted))
                .collect(),
            None => named.clone(),
        };
        match found[..] {
            [only] => Some(only),
            [] => {
                let types = display_all(wanted.unwrap_or_default());
                let message =
                    format!("`{short}` has no method `{name}` with the parameters ({types})");
                let mut problem = Diagnostic::new(&codes::PATCH_TARGET_MISSING, message);
                for method in named.iter().take(8) {
                    problem = problem.note(format!("there is {}", self.describe(method)));
                }
                self.add(problem);
                None
            }
            _ => {
                let count = found.len();
                let mut problem = Diagnostic::new(
                    &codes::PATCH_TARGET_AMBIGUOUS,
                    format!("`{short}` has {count} methods `{name}`"),
                );
                for method in found.iter().take(8) {
                    problem = problem.note(format!("there is {}", self.describe(method)));
                }
                // An empty list picks the one without parameters.
                let first = self.signature(&found[0]).params;
                let types: Vec<String> = first
                    .iter()
                    .map(|ty| format!(", typeof({})", display(plain(ty))))
                    .collect();
                let types = if types.is_empty() {
                    ", new System.Type[0]".to_owned()
                } else {
                    types.concat()
                };
                self.add(problem.help(format!(
                    "add the parameter types, for example [{}(typeof({short}), \"{name}\"{types})]",
                    self.kind.name()
                )));
                None
            }
        }
    }

    fn methods_named(&self, ty: TypeDef<'a>, name: &str) -> Vec<Method<'a>> {
        ty.methods()
            .filter(|method| {
                method.name() == name || original_name(method).as_deref() == Some(name)
            })
            .filter(|method| !is_wrapper(method.name(), &self.signature(method)))
            .collect()
    }

    fn missing_method(&self, ty: TypeDef<'a>, short: &str, name: &str) -> Diagnostic {
        let game = self.world.game;
        let problem = Diagnostic::new(
            &codes::PATCH_TARGET_MISSING,
            format!("`{short}` has no method `{name}`"),
        );
        let own = Type::Class(TypeName::new(game.bindings().name(), ty.full_name()));
        for base in &self.world.bases(&own) {
            let Some(Resolved::Defined(Origin::Game(_), base)) =
                base.name().map(|name| self.world.resolve(name))
            else {
                break;
            };
            let owner = short_name(base.full_name());
            if let Some(is_static) = self.field_named(base, name) {
                return field_problem(&owner, name, is_static);
            }
            if !self.methods_named(base, name).is_empty() {
                return problem.help(format!("`{owner}` declares it, so use typeof({owner})"));
            }
        }
        if let Some(property) = ty.properties().find(|property| property.name() == name) {
            let accessors = [property.getter(), property.setter()].into_iter().flatten();
            let names: Vec<String> = accessors
                .map(|accessor| format!("\"{}\"", accessor.name()))
                .collect();
            return problem.help(format!(
                "`{name}` is a property; patch {}",
                names.join(" or ")
            ));
        }
        // Those of a field are only in the bindings.
        let known = ty.methods().filter(|method| {
            method.name() != ".ctor" && matches!(game.member(method), Some(GameMember::Method(_)))
        });
        problem.suggest(name, known.map(|method| method.name()))
    }

    /// Whether a type of the game has a field of this name, and whether that is static. In the bindings
    /// most of them are properties.
    fn field_named(&self, ty: TypeDef<'a>, name: &str) -> Option<bool> {
        if let Some(field) = ty.fields().find(|field| field.name() == name) {
            return Some(field.is_static());
        }
        let property = ty.properties().find(|property| property.name() == name)?;
        let accessor = property.getter().or(property.setter())?;
        let is_field = matches!(
            self.world.game.member(&accessor),
            Some(GameMember::Field(_))
        );
        is_field.then(|| accessor.is_static())
    }

    /// Whether there is code of its own to change. Also refuses what only the bindings have.
    fn check_code(&mut self, ty: TypeDef<'a>, method: Method<'a>) -> Option<()> {
        let game = self.world.game;
        let short = short_name(ty.full_name());
        let name = format!("{short}.{}", method.name());
        match game.member(&method) {
            Some(GameMember::Method(_)) => {}
            Some(GameMember::Field(_)) => {
                let (_, field) = describe(method.name());
                self.add(field_problem(&short, field, method.is_static()));
                return None;
            }
            None => {
                let message =
                    format!("`{name}` only exists in StageTour.dll, the game has no such method");
                self.fail(
                    &codes::PATCH_TARGET_MISSING,
                    message,
                    "patch another method",
                );
                return None;
            }
        }
        let target = game.method(&method)?;
        let def = game.method_def(target);
        let is_abstract = def.flags & flags::METHOD_ABSTRACT != 0;
        if !def.generics.is_empty() {
            let message = format!("`{name}` is generic, so it cannot be patched");
            self.fail(
                &codes::PATCH_TARGET_GENERIC,
                message,
                "patch a method that is not generic and calls this one",
            );
        } else if is_abstract || game.api().ty(target.ty).kind == TypeKind::Interface {
            let message = format!("`{name}` is abstract, so it has no code");
            self.fail(
                &codes::PATCH_TARGET_NO_CODE,
                message,
                "patch it in the class that implements it",
            );
        } else if def.rva == 0 {
            let message = format!("`{name}` has no code in the game");
            let help = "Unity removed it because nothing calls it; patch another method";
            self.fail(&codes::PATCH_TARGET_NO_CODE, message, help);
        } else if def.sharers != 1 {
            let message = format!(
                "`{name}` shares its code with {} other methods",
                def.sharers.saturating_sub(1)
            );
            let help = "patch a method that calls it, or one that it calls";
            self.fail(&codes::PATCH_TARGET_SHARED, message, help);
        } else if def.params.len() > MAX_PARAMETERS {
            let message = format!("`{name}` has too many parameters to be patched");
            self.fail(
                &codes::PATCH_TARGET_NO_CODE,
                message,
                "patch a method that calls it",
            );
        }
        Some(())
    }

    fn check_signature(&mut self, ty: TypeDef<'a>, method: Method<'a>, target: GameMethod) {
        let Ok(signature) = self.patch.signature() else {
            return;
        };
        let assembly = &self.world.subject.dlls[self.place.dll].assembly;
        let patch = assembly.name_method(&signature);
        let game = self.signature(&method);
        let names = param_names(&self.patch, patch.params.len());
        self.check_return(&patch, &game, &names);

        let bindings = self.world.game.bindings();
        let own_type = Type::Class(TypeName::new(bindings.name(), ty.full_name()));
        let is_struct = matches!(
            self.world.game.api().ty(target.ty).kind,
            TypeKind::Struct | TypeKind::Enum
        );
        let game_names = param_names(&method, game.params.len());
        for (name, wanted) in names.iter().zip(&patch.params) {
            match name.as_str() {
                "original" => self.check_original(wanted, &game),
                "self" if !game.has_this => {
                    let message = format!("`{}` is static, so there is no `self`", self.target);
                    self.fail_parameter(&codes::PATCH_SELF, message, name, "remove the parameter");
                }
                "self" => {
                    if matches!(wanted.unmodified(), Type::ByRef(_)) && !is_struct {
                        let keyword = self.keyword(name);
                        let message =
                            format!("`self` cannot be `{keyword}`, the object stays the same");
                        self.fail_parameter(
                            &codes::PATCH_SELF,
                            message,
                            name,
                            &format!("remove `{keyword}`"),
                        );
                    } else {
                        self.check_type(&codes::PATCH_SELF, name, wanted, &own_type);
                    }
                }
                "result" if game.ret != Type::Void => {
                    if self.kind == Kind::Replace {
                        let message = "a replacement has no parameter `result`".to_owned();
                        self.fail_parameter(
                            &codes::PATCH_RESULT,
                            message,
                            name,
                            "return the result instead",
                        );
                    } else {
                        self.check_type(&codes::PATCH_RESULT, name, wanted, &game.ret);
                    }
                }
                _ => match game_names
                    .iter()
                    .position(|known| known == name && !name.is_empty())
                {
                    Some(index) => self.check_type(
                        &codes::PATCH_PARAMETER_TYPE,
                        name,
                        wanted,
                        &game.params[index],
                    ),
                    None if name == "result" => {
                        let message =
                            format!("`{}` returns nothing, so there is no `result`", self.target);
                        self.fail_parameter(
                            &codes::PATCH_RESULT,
                            message,
                            name,
                            "remove the parameter",
                        );
                    }
                    None => self.unknown_parameter(name, &game, &game_names),
                },
            }
        }
        self.check_copies(&names, &patch, &game_names, &game);
    }

    /// Writing to a parameter without `ref` looks as if it changed something in the game.
    fn check_copies(&mut self, names: &[String], patch: &Sig, game_names: &[String], game: &Sig) {
        // Without the original nobody else gets the values, so they belong to the replacement.
        if self.kind == Kind::Replace && !names.iter().any(|name| name == "original") {
            return;
        }
        // Code that cannot be read is reported by the sandbox.
        let written = self.flow.written_arguments(&self.patch).unwrap_or_default();
        for (argument, offsets) in written {
            let Some(index) = argument.checked_sub(usize::from(patch.has_this)) else {
                continue;
            };
            let name = names[index].as_str();
            let is_ref = |ty: &Ty| matches!(ty.unmodified(), Type::ByRef(_));
            let actual = match name {
                _ if is_ref(&patch.params[index]) => continue,
                // The object stays the same, so nobody expects to change it.
                "self" | "original" | "" => continue,
                "result" if game.ret != Type::Void => &game.ret,
                _ => match game_names.iter().position(|known| known == name) {
                    Some(index) => &game.params[index],
                    None => continue,
                },
            };
            let reference = format!("`ref {} {name}`", display(plain(actual)));
            let help = if self.kind == Kind::After && name != "result" && !is_ref(actual) {
                format!(
                    "`{}` has already run; change the value in a [Before] patch, with {reference}",
                    self.target
                )
            } else {
                format!(
                    "write {reference} to change it in the game, or use a variable of the patch for it"
                )
            };
            let message =
                format!("this changes only a copy of `{name}`, not the value in the game");
            let places: Vec<Place> = offsets
                .iter()
                .map(|offset| Place {
                    offset: *offset,
                    ..self.place
                })
                .collect();
            self.report.add_at(
                Diagnostic::new(&codes::PATCH_CHANGES_COPY, message).help(help),
                &places,
            );
        }
    }

    fn check_return(&mut self, patch: &Sig, game: &Sig, names: &[String]) {
        let ret = patch.ret.unmodified();
        let returned = game.ret.unmodified();
        let is_flow = ret
            .name()
            .is_some_and(|name| self.world.is_patchbay(name, "Patchbay.Flow"));
        match self.kind {
            Kind::Before if is_flow => {
                let has_result = names
                    .iter()
                    .zip(&patch.params)
                    .any(|(name, ty)| name == "result" && self.can_write(name, ty));
                if *returned != Type::Void && !has_result {
                    let ty = display(returned);
                    let message = format!(
                        "the patch can skip `{}`, which returns `{ty}`, but gives no result",
                        self.target
                    );
                    let help = format!("add the parameter `ref {ty} result`, or return void");
                    self.fail(&codes::PATCH_SKIP_WITHOUT_RESULT, message, &help);
                }
            }
            Kind::Before if *ret != Type::Void => {
                let message = format!(
                    "a [Before] patch returns void or Flow, not `{}`",
                    display(ret)
                );
                self.fail(&codes::PATCH_RETURN_TYPE, message, "");
            }
            Kind::After if *ret != Type::Void => {
                let message = format!("an [After] patch returns void, not `{}`", display(ret));
                let help = if *returned == Type::Void {
                    ""
                } else {
                    "use the parameter `ref result` to change the result"
                };
                self.fail(&codes::PATCH_RETURN_TYPE, message, help);
            }
            Kind::Replace if self.world.canonical(ret) != self.world.canonical(returned) => {
                let message = format!(
                    "`{}` returns `{}`, so its replacement cannot return `{}`",
                    self.target,
                    display(returned),
                    display(ret)
                );
                self.fail(&codes::PATCH_RETURN_TYPE, message, "");
            }
            _ => {}
        }
    }

    fn check_original(&mut self, wanted: &Ty, game: &Sig) {
        if self.kind != Kind::Replace {
            let message = format!("a [{}] patch has no parameter `original`", self.kind.name());
            let help = "remove it: the original runs by itself";
            return self.fail_parameter(&codes::PATCH_ORIGINAL, message, "original", help);
        }
        let returned = game.ret.unmodified();
        let is_right = match wanted.unmodified() {
            Type::Value(name) => {
                *returned == Type::Void && self.world.is_patchbay(name, "Patchbay.Original")
            }
            Type::Generic {
                name, arguments, ..
            } => {
                self.world.is_patchbay(name, "Patchbay.Original`1")
                    && arguments.len() == 1
                    && self.world.canonical(&arguments[0]) == self.world.canonical(returned)
            }
            _ => false,
        };
        if !is_right {
            let expected = match returned {
                Type::Void => "Original".to_owned(),
                ty => format!("Original<{}>", display(ty)),
            };
            let message = format!(
                "`original` has to be `{expected}`, not `{}`",
                display(wanted)
            );
            self.fail_parameter(&codes::PATCH_ORIGINAL, message, "original", "");
        }
    }

    /// The same type, or for looking only, a class above it.
    fn check_type(&mut self, code: &'static Code, name: &str, wanted: &Ty, actual: &Ty) {
        let actual = plain(actual);
        let is_ref = matches!(wanted.unmodified(), Type::ByRef(_));
        let same = |a: &Ty, b: &Ty| {
            without_kind(&self.world.canonical(a)) == without_kind(&self.world.canonical(b))
        };
        let is_base = || {
            let above = self.world.bases(actual);
            let is_object = |ty: &Ty| {
                ty.name().is_some_and(|name| {
                    self.world
                        .is_patchbay(name, "Patchbay.Interop.Il2CppObject")
                })
            };
            above
                .iter()
                .position(|base| same(plain(wanted), base))
                .is_some_and(|at| above[at..].iter().any(is_object))
        };
        if same(plain(wanted), actual) || (!is_ref && is_base()) {
            return;
        }
        let actual = display(actual);
        let message = format!(
            "`{name}` is `{actual}` in the game, not `{}`",
            display(plain(wanted))
        );
        let keyword = if is_ref {
            format!("{} ", self.keyword(name))
        } else {
            String::new()
        };
        self.fail_parameter(
            code,
            message,
            name,
            &format!("write `{keyword}{actual} {name}`"),
        );
    }

    fn unknown_parameter(&mut self, name: &str, game: &Sig, game_names: &[String]) {
        let mut known: Vec<&str> = Vec::new();
        if game.has_this {
            known.push("self");
        }
        known.extend(
            game_names
                .iter()
                .map(String::as_str)
                .filter(|name| !name.is_empty()),
        );
        if self.kind == Kind::Replace {
            known.push("original");
        } else if game.ret != Type::Void {
            known.push("result");
        }
        let message = format!("`{}` has no parameter `{name}`", self.target);
        let mut problem = Diagnostic::new(&codes::PATCH_UNKNOWN_PARAMETER, message)
            .suggest(name, known.iter().copied());
        problem = match known.is_empty() {
            true => problem.help("remove the parameter"),
            false => problem.note(format!("possible names are {}", known.join(", "))),
        };
        self.report.add_at_parameter(problem, self.place, name);
    }

    fn fail_parameter(&mut self, code: &'static Code, message: String, name: &str, help: &str) {
        let mut problem = Diagnostic::new(code, message);
        if !help.is_empty() {
            problem = problem.help(help);
        }
        self.report.add_at_parameter(problem, self.place, name);
    }

    /// Of a method in the bindings.
    fn signature(&self, method: &Method) -> Sig {
        let bindings = self.world.game.bindings();
        // The checker wrote or verified this assembly itself.
        method
            .signature()
            .map(|signature| bindings.name_method(&signature))
            .expect("the bindings are readable")
    }

    fn describe(&self, method: &Method) -> String {
        let signature = self.signature(method);
        let names: Vec<_> = method
            .params()
            .map(|param| (usize::from(param.sequence()), param.name()))
            .collect();
        let params: Vec<String> = signature
            .params
            .iter()
            .enumerate()
            .map(|(index, ty)| {
                let name = names
                    .iter()
                    .find(|(sequence, _)| *sequence == index + 1)
                    .map_or("", |(_, name)| name);
                format!("{} {name}", display(ty)).trim_end().to_owned()
            })
            .collect();
        format!("{}({})", method.name(), params.join(", "))
    }

    fn with_assembly(&self, name: &TypeName) -> TypeName {
        let own = &self.world.subject.dlls[self.place.dll].assembly;
        match &*name.assembly {
            "" if own.find_type(&name.name).is_some() => TypeName::new(own.name(), &name.name),
            "" => TypeName::new("System.Runtime", &name.name),
            _ => name.clone(),
        }
    }

    fn named_type(&self, name: &ReflectionName) -> Option<Ty> {
        types::from_text(name, &|name| {
            let name = self.with_assembly(name);
            let primitive =
                types::primitive(&name.name).filter(|_| self.world.is_framework(&name, &name.name));
            primitive.unwrap_or(Type::Class(name))
        })
    }
}

/// Somebody named a field of the game, or what the bindings have instead of it.
fn field_problem(ty: &str, field: &str, is_static: bool) -> Diagnostic {
    let owner = if is_static { ty } else { "self" };
    let message = format!("`{ty}.{field}` is a field, and only methods can be patched");
    Diagnostic::new(&codes::PATCH_TARGET_MISSING, message).help(format!(
        "patch a method that uses the field; there you can read and change `{owner}.{field}`"
    ))
}

/// Empty for those without a name.
fn param_names(method: &Method, count: usize) -> Vec<String> {
    let mut names = vec![String::new(); count];
    for param in method.params() {
        if let Some(name) = usize::from(param.sequence())
            .checked_sub(1)
            .and_then(|at| names.get_mut(at))
        {
            *name = param.name().to_owned();
        }
    }
    names
}

/// Without `ref` and modifiers.
fn plain(ty: &Ty) -> &Ty {
    match ty.unmodified() {
        Type::ByRef(target) => target.unmodified(),
        other => other,
    }
}
