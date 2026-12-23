//! What programs use of the bindings.

use crate::Result;
use patchbay_clr::{Assembly, MemberSig, Method, Table, Token, TypeDef, TypeName};
use std::collections::{BTreeSet, HashSet};

pub const BINDINGS: &str = "StageTour";

#[derive(Default)]
pub struct Uses {
    pub types: HashSet<Token>,
    /// Methods and fields. A property or event is used if one of its accessors is.
    pub members: HashSet<Token>,
    /// Members of which only the name is needed, for `nameof`.
    pub names: BTreeSet<(Token, String)>,
}

impl Uses {
    /// `programs` are what the compiler made of `sources` and `bindings`.
    pub fn find(bindings: &Assembly, programs: &[Assembly], sources: &str) -> Result<Self> {
        let mut uses = Self::default();
        for program in programs {
            uses.add_references(bindings, program)?;
        }
        uses.add_mentioned(bindings, sources)?;
        uses.add_alternatives(bindings)?;
        uses.remove_known_names(bindings)?;
        Ok(uses)
    }

    /// What the program needs at run time.
    fn add_references(&mut self, bindings: &Assembly, program: &Assembly) -> Result<()> {
        for token in program.tokens(Table::TypeRef) {
            let name = program.type_name(token).expect("the table has it");
            if &*name.assembly == BINDINGS {
                self.types.insert(definition(bindings, name)?.token());
            }
        }
        for token in program.tokens(Table::MemberRef) {
            let member = program.resolve_member(token)?;
            let Some(name) = member
                .declaring_name()
                .filter(|name| &*name.assembly == BINDINGS)
            else {
                continue;
            };
            let ty = definition(bindings, name)?;
            let mut fields = ty.fields().filter(|field| field.name() == &*member.name);
            let mut methods = ty.methods().filter(|method| {
                method.name() == &*member.name
                    && method.signature().is_ok_and(|signature| {
                        MemberSig::Method(bindings.name_method(&signature)) == member.signature
                    })
            });
            let found = match member.signature {
                MemberSig::Field(_) => fields.next().map(|field| field.token()),
                MemberSig::Method(_) => methods.next().map(|method| method.token()),
            };
            self.members
                .insert(found.ok_or_else(|| format!("there is no {name}.{}", member.name))?);
        }
        Ok(())
    }

    /// What only the sources know: a constant is a number in the program, and `nameof` a text.
    fn add_mentioned(&mut self, bindings: &Assembly, sources: &str) -> Result<()> {
        let mentioned = mentioned_members(sources);
        let named: HashSet<_> = sources
            .split("nameof(")
            .skip(1)
            .filter_map(|rest| rest.split(')').next())
            .flat_map(mentioned_members)
            .collect();
        let imported: HashSet<&str> = sources
            .lines()
            .filter_map(|line| line.strip_prefix("using ")?.strip_suffix(';'))
            .collect();
        for ty in bindings.types() {
            let name = ty.name().split('`').next().unwrap_or_default();
            let outermost = around(ty).last().unwrap_or(ty);
            if !self.types.contains(&ty.token()) && !imported.contains(outermost.namespace()) {
                continue;
            }
            for &(_, member) in mentioned.iter().filter(|(owner, _)| *owner == name) {
                let constant = ty
                    .fields()
                    .find(|field| field.is_static() && field.name() == member);
                if let Some(constant) = constant {
                    self.members.insert(constant.token());
                } else if named.contains(&(name, member)) && has_member(bindings, ty, member)? {
                    self.names.insert((ty.token(), member.to_owned()));
                } else {
                    continue;
                }
                self.types.extend(around(ty).map(|ty| ty.token()));
            }
        }
        Ok(())
    }

    /// Other methods with a name that is used, and all operators.
    ///
    /// Without them, code that is written later could compile and still do something else than with
    /// the full bindings: `==` would compare references, and a number would be converted for the
    /// only overload there is.
    fn add_alternatives(&mut self, bindings: &Assembly) -> Result<()> {
        for ty in self.types.iter().filter_map(|&ty| bindings.type_def(ty)) {
            let mut names: HashSet<&str> = self
                .names
                .iter()
                .filter(|(owner, _)| *owner == ty.token())
                .map(|(_, name)| name.as_str())
                .collect();
            for base in with_bases(bindings, ty)? {
                let used = base
                    .methods()
                    .filter(|method| self.members.contains(&method.token()))
                    .map(|method| method.name())
                    .filter(|&name| name != ".ctor" || base.token() == ty.token());
                names.extend(used);
            }
            for method in ty.methods() {
                const PUBLIC: u16 = 6;
                let is_alternative =
                    names.contains(method.name()) || method.name().starts_with("op_");
                if is_alternative && method.flags() & 7 == PUBLIC && self.knows_types(&method)? {
                    self.members.insert(method.token());
                }
            }
        }
        Ok(())
    }

    /// Whether all types of the bindings in the signature are used anyway.
    fn knows_types(&self, method: &Method) -> Result<bool> {
        let mut knows = true;
        method.signature()?.map(&mut |name| {
            knows &= !name.is(Table::TypeDef) || self.types.contains(name);
        });
        Ok(knows)
    }

    /// A member that is there anyway has its name.
    fn remove_known_names(&mut self, bindings: &Assembly) -> Result<()> {
        for (token, name) in std::mem::take(&mut self.names) {
            let ty = bindings.type_def(token).expect("it was found there");
            let is_known = with_bases(bindings, ty)?.iter().any(|ty| {
                let mut methods = ty.methods().filter(|method| {
                    self.types.contains(&ty.token()) && self.members.contains(&method.token())
                });
                methods.any(|method| member_of(method.name()) == name)
            });
            if !is_known {
                self.names.insert((token, name));
            }
        }
        Ok(())
    }
}

pub fn definition<'a>(bindings: &'a Assembly, name: &TypeName) -> Result<TypeDef<'a>> {
    Ok(bindings
        .find_type(&name.name)
        .ok_or_else(|| format!("there is no {name}"))?)
}

/// The type itself and those it is in.
fn around(ty: TypeDef<'_>) -> impl Iterator<Item = TypeDef<'_>> {
    std::iter::successors(Some(ty), TypeDef::declaring_type)
}

/// The type itself and those above it in the bindings.
fn with_bases<'a>(bindings: &'a Assembly, ty: TypeDef<'a>) -> Result<Vec<TypeDef<'a>>> {
    let mut all = vec![ty];
    let mut next = ty.base();
    while let Some(base) = next.take() {
        let base = bindings.resolve_type(base)?;
        if let Some(name) = base.name().filter(|name| &*name.assembly == BINDINGS) {
            let ty = definition(bindings, name)?;
            all.push(ty);
            next = ty.base();
        }
    }
    Ok(all)
}

fn has_member(bindings: &Assembly, ty: TypeDef, name: &str) -> Result<bool> {
    Ok(with_bases(bindings, ty)?.iter().any(|ty| {
        ty.methods().any(|method| member_of(method.name()) == name)
            || ty.fields().any(|field| field.name() == name)
    }))
}

/// The property or event an accessor belongs to. Other methods are their own.
fn member_of(method: &str) -> &str {
    ["get_", "set_", "subscribe_", "unsubscribe_"]
        .iter()
        .find_map(|start| method.strip_prefix(start))
        .unwrap_or(method)
}

/// Every type and member with only a point between them, such as `SceneIndex.Menu`.
fn mentioned_members(sources: &str) -> HashSet<(&str, &str)> {
    let is_end = |letter: char| letter != '_' && !letter.is_alphanumeric();
    let parts: Vec<&str> = sources.split('.').collect();
    parts
        .windows(2)
        .filter_map(|pair| {
            Some((
                pair[0].rsplit(is_end).next()?,
                pair[1].split(is_end).next()?,
            ))
        })
        .filter(|(left, right)| !left.is_empty() && !right.is_empty())
        .collect()
}
