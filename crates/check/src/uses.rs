//! Every type and member the DLLs of a mod refer to, with the places that do.
//!
//! The tables of a DLL list each reference once, so nothing can be used without being listed. The code
//! only adds where. A reference nothing seems to use is still reported: that is how one would hide it.

use crate::report::Place;
use crate::subject::Mod;
use crate::types::{self, Ty};
use patchbay_clr::{
    Assembly, ClauseKind, Error, Instruction, Member, MemberSig, Operand, ReflectionName, Table,
    Token, TypeName, Value,
};
use std::collections::HashMap;

/// Enough places to show; a mod may use something thousands of times.
const MAX_PLACES: usize = 200;

pub struct TypeUse {
    pub name: TypeName,
    /// Some signature says that it is a struct.
    pub is_value: bool,
    pub places: Vec<Place>,
}

pub struct MemberUse {
    /// Without the arguments of generic methods.
    pub member: Member,
    pub places: Vec<Place>,
}

#[derive(Default)]
pub struct Uses {
    pub types: Vec<TypeUse>,
    pub members: Vec<MemberUse>,
}

/// A part of a DLL that cannot be read.
pub struct Unreadable {
    pub place: Place,
    pub error: Error,
}

type MemberKey = (usize, Ty, String, MemberSig<TypeName>);

#[derive(Default)]
struct Collector {
    uses: Uses,
    /// Types and members of each DLL apart, because the same name can mean different things in them.
    types: HashMap<(usize, TypeName), usize>,
    members: HashMap<MemberKey, usize>,
}

/// Uses of all DLLs of a mod. Types and members a DLL defines itself are left out.
pub fn collect(subject: &Mod) -> Result<Uses, Vec<Unreadable>> {
    let mut collector = Collector::default();
    let mut problems = Vec::new();
    for (dll, assembly) in subject.dlls.iter().map(|dll| &dll.assembly).enumerate() {
        collector.assembly(dll, assembly, &mut problems);
    }
    if problems.is_empty() {
        Ok(collector.uses)
    } else {
        Err(problems)
    }
}

impl Collector {
    fn assembly(&mut self, dll: usize, assembly: &Assembly, problems: &mut Vec<Unreadable>) {
        let mut check = |place: Place, result: Result<(), Error>| {
            if let Err(error) = result {
                problems.push(Unreadable { place, error });
            }
        };
        for method in assembly.methods() {
            let place = Place {
                dll,
                owner: method.token(),
                offset: 0,
            };
            check(place, self.method(assembly, place));
        }
        for ty in assembly.types() {
            let place = Place {
                dll,
                owner: ty.token(),
                offset: 0,
            };
            check(place, self.type_def(assembly, place));
        }
        let place = Place {
            dll,
            owner: Token::ASSEMBLY,
            offset: 0,
        };
        for owner in [Token::ASSEMBLY, Token::MODULE] {
            check(place, self.attributes(assembly, owner, place));
        }
        // Whatever is left has no place, but it exists.
        for token in assembly.tokens(Table::MemberRef) {
            check(
                place,
                assembly
                    .resolve_member(token)
                    .map(|member| self.member(assembly, member, dll, None)),
            );
        }
        for token in assembly.tokens(Table::TypeRef) {
            if let Some(name) = assembly.type_name(token) {
                self.name(name, false, dll, None);
            }
        }
    }

    fn method(&mut self, assembly: &Assembly, place: Place) -> Result<(), Error> {
        let Some(method) = assembly.method(place.owner) else {
            return Ok(());
        };
        self.attributes(assembly, place.owner, place)?;
        for param in method.params() {
            self.attributes(assembly, param.token(), place)?;
        }
        let signature = assembly.name_method(&method.signature()?);
        for ty in signature.params.iter().chain([&signature.ret]) {
            self.ty(ty, place);
        }
        let Some(body) = method.body()? else {
            return Ok(());
        };
        for instruction in &body.instructions {
            self.instruction(
                assembly,
                instruction,
                Place {
                    offset: instruction.offset,
                    ..place
                },
            )?;
        }
        for local in &body.locals {
            self.ty(&assembly.name_type(local), place);
        }
        for clause in &body.clauses {
            if let ClauseKind::Catch(ty) = clause.kind {
                self.ty(
                    &assembly.resolve_type(ty)?,
                    Place {
                        offset: clause.handler_start,
                        ..place
                    },
                );
            }
        }
        Ok(())
    }

    fn instruction(
        &mut self,
        assembly: &Assembly,
        instruction: &Instruction,
        place: Place,
    ) -> Result<(), Error> {
        let Operand::Token(token) = instruction.operand else {
            return Ok(());
        };
        match token.table() {
            Some(Table::TypeDef | Table::TypeRef | Table::TypeSpec) => {
                self.ty(&assembly.resolve_type(token)?, place);
            }
            Some(Table::Field | Table::MethodDef | Table::MemberRef | Table::MethodSpec) => {
                let member = assembly.resolve_member(token)?;
                self.member(assembly, member, place.dll, Some(place));
            }
            _ => {}
        }
        Ok(())
    }

    fn type_def(&mut self, assembly: &Assembly, place: Place) -> Result<(), Error> {
        let Some(ty) = assembly.type_def(place.owner) else {
            return Ok(());
        };
        self.attributes(assembly, place.owner, place)?;
        for token in ty.base().into_iter().chain(ty.interfaces()) {
            self.ty(&assembly.resolve_type(token)?, place);
        }
        for field in ty.fields() {
            self.attributes(assembly, field.token(), place)?;
            self.ty(&assembly.name_type(&field.signature()?), place);
        }
        for property in ty.properties() {
            self.attributes(assembly, property.token(), place)?;
        }
        for event in ty.events() {
            self.attributes(assembly, event.token(), place)?;
        }
        Ok(())
    }

    fn attributes(&mut self, assembly: &Assembly, owner: Token, place: Place) -> Result<(), Error> {
        for attribute in assembly.attributes(owner) {
            let constructor = attribute.constructor()?;
            // The targets of patches have rules of their own.
            let is_patch = constructor
                .declaring_name()
                .is_some_and(|name| name.name.starts_with("Patchbay."));
            self.member(assembly, constructor, place.dll, Some(place));
            if let Some(values) = attribute.values().ok().filter(|_| !is_patch) {
                let named = values.named.iter().map(|named| &named.value);
                values
                    .positional
                    .iter()
                    .chain(named)
                    .for_each(|value| self.value(assembly, value, place));
            }
        }
        Ok(())
    }

    /// `typeof` in an attribute is a text in the DLL.
    fn value(&mut self, assembly: &Assembly, value: &Value, place: Place) {
        match value {
            Value::Type(text) => {
                if let Ok(name) = ReflectionName::parse(text) {
                    self.type_text(assembly, &name, place);
                }
            }
            Value::Array(values) => values
                .iter()
                .for_each(|value| self.value(assembly, value, place)),
            Value::Boxed(value) => self.value(assembly, value, place),
            Value::Constant(_) | Value::Enum { .. } => {}
        }
    }

    fn type_text(&mut self, assembly: &Assembly, name: &ReflectionName, place: Place) {
        let ty = match &*name.ty.assembly {
            "" if assembly.find_type(&name.ty.name).is_some() => {
                TypeName::new(assembly.name(), &name.ty.name)
            }
            "" => TypeName::new("System.Runtime", &name.ty.name),
            _ => name.ty.clone(),
        };
        self.name(&ty, false, place.dll, Some(place));
        name.arguments
            .iter()
            .for_each(|argument| self.type_text(assembly, argument, place));
    }

    fn member(
        &mut self,
        assembly: &Assembly,
        mut member: Member,
        dll: usize,
        place: Option<Place>,
    ) {
        let arguments = std::mem::take(&mut member.generic_arguments);
        let mut mentioned = vec![&member.declaring];
        mentioned.extend(&arguments);
        match &member.signature {
            MemberSig::Field(ty) => mentioned.push(ty),
            MemberSig::Method(signature) => {
                mentioned.extend(signature.params.iter().chain([&signature.ret]))
            }
        }
        for ty in mentioned {
            types::names(ty, &mut |name, is_value| {
                self.name(name, is_value, dll, place)
            });
        }
        // Its own members are not interesting, unless the reference could mean an inherited one.
        let is_own = member.declaring_name().is_some_and(|name| {
            *name.assembly == *assembly.name()
                && assembly
                    .find_type(&name.name)
                    .is_some_and(|ty| defines(&ty, &member))
        });
        if is_own {
            return;
        }
        let key = (
            dll,
            member.declaring.clone(),
            member.name.clone(),
            member.signature.clone(),
        );
        let uses = &mut self.uses.members;
        let index = *self.members.entry(key).or_insert_with(|| {
            uses.push(MemberUse {
                member,
                places: Vec::new(),
            });
            uses.len() - 1
        });
        add_place(&mut uses[index].places, place);
    }

    fn ty(&mut self, ty: &Ty, place: Place) {
        types::names(ty, &mut |name, is_value| {
            self.name(name, is_value, place.dll, Some(place))
        });
    }

    fn name(&mut self, name: &TypeName, is_value: bool, dll: usize, place: Option<Place>) {
        let uses = &mut self.uses.types;
        let index = *self.types.entry((dll, name.clone())).or_insert_with(|| {
            uses.push(TypeUse {
                name: name.clone(),
                is_value: false,
                places: Vec::new(),
            });
            uses.len() - 1
        });
        uses[index].is_value |= is_value;
        add_place(&mut uses[index].places, place);
    }
}

fn add_place(places: &mut Vec<Place>, place: Option<Place>) {
    if let Some(place) = place.filter(|place| places.len() < MAX_PLACES && !places.contains(place))
    {
        places.push(place);
    }
}

fn defines(ty: &patchbay_clr::TypeDef, member: &Member) -> bool {
    match &member.signature {
        MemberSig::Field(_) => ty.fields().any(|field| field.name() == member.name),
        MemberSig::Method(signature) => ty.methods().any(|method| {
            method.name() == member.name
                && method.signature().is_ok_and(|own| {
                    own.params.len() == signature.params.len()
                        && own.generic_count == signature.generic_count
                })
        }),
    }
}
