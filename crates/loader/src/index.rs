//! Index mode: writes down everything IL2CPP knows about the game, then ends the process.
//!
//! This runs right after `il2cpp_init`. All types can be looked at, but no game code has run and
//! the engine does not exist, so nothing here may start a static constructor of the game or call
//! into the engine. The process never gets as far as a window or a login.

use crate::il2cpp::{Class, Event, Field, Il2Cpp, Method, Property, Type};
use crate::{generic_code, log};
use core::ffi::{CStr, c_void};
use patchbay_gameapi::{
    Assembly, Build, Constant, EventDef, FieldDef, GameApi, MethodDef, Param, PropertyDef, SigId,
    StrId, TypeDef, TypeId, TypeKind, TypeSig, flags,
};
use std::collections::HashMap;
use std::io::Read;
use std::path::Path;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{
    EXCEPTION_ACCESS_VIOLATION, EXCEPTION_ILLEGAL_INSTRUCTION, EXCEPTION_STACK_OVERFLOW,
};
use windows_sys::Win32::System::Diagnostics::Debug::{
    AddVectoredExceptionHandler, EXCEPTION_CONTINUE_SEARCH, EXCEPTION_POINTERS,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};

/// Many times what it takes. A launcher waiting for this process must get an answer.
const TIME_LIMIT: Duration = Duration::from_secs(120);

/// Never returns: the process ends with code 0 if the index was written.
pub fn run(output: &Path, game_assembly: *mut c_void) -> ! {
    unsafe { AddVectoredExceptionHandler(1, Some(end_after_crash)) };
    std::thread::spawn(|| {
        std::thread::sleep(TIME_LIMIT);
        fail(&format!(
            "creating the game index took longer than {} s",
            TIME_LIMIT.as_secs()
        ));
    });
    match std::panic::catch_unwind(|| write_index(output, game_assembly)) {
        Ok(Ok(())) => end_process(crate::OK),
        Ok(Err(problem)) => fail(&format!("cannot create the game index: {problem}")),
        // The panic hook has already written the reason.
        Err(_) => end_process(crate::PANICKED),
    }
}

fn fail(problem: &str) -> ! {
    log::error(problem);
    end_process(crate::FAILED)
}

/// `ExitProcess` would run the shutdown code of an engine that never started.
fn end_process(code: u32) -> ! {
    unsafe { TerminateProcess(GetCurrentProcess(), code) };
    std::process::abort()
}

/// Without this a crash would show Unity's crash window and send the game's developer a report
/// about something that is not their fault.
unsafe extern "system" fn end_after_crash(pointers: *mut EXCEPTION_POINTERS) -> i32 {
    let record = unsafe { &*(*pointers).ExceptionRecord };
    match record.ExceptionCode {
        EXCEPTION_ACCESS_VIOLATION | EXCEPTION_ILLEGAL_INSTRUCTION | EXCEPTION_STACK_OVERFLOW => {
            fail(&format!(
                "cannot create the game index: crash {:#x} at {:p}",
                record.ExceptionCode, record.ExceptionAddress
            ))
        }
        _ => EXCEPTION_CONTINUE_SEARCH,
    }
}

fn write_index(output: &Path, game_assembly: *mut c_void) -> Result<(), String> {
    let started = Instant::now();
    let il2cpp = unsafe { Il2Cpp::load(game_assembly) }?;
    // Objects made here are only referenced from Rust. The process ends before memory matters.
    il2cpp.gc_disable()?;

    let game = std::env::current_exe().map_err(|error| format!("where is the game? {error}"))?;
    let read = |path: &Path| {
        std::fs::read(path).map_err(|error| format!("cannot read {}: {error}", path.display()))
    };
    let dll = read(&game.with_file_name("GameAssembly.dll"))?;
    let data = game.with_file_name(format!(
        "{}_Data",
        game.file_stem().unwrap_or_default().to_string_lossy()
    ));
    let build = Build {
        game_assembly: crate::sha256(&dll),
        metadata: crate::sha256(&read(
            &data.join("il2cpp_data/Metadata/global-metadata.dat"),
        )?),
        unity: unity_version(&data.join("globalgamemanagers"))?,
    };
    log::info(&format!(
        "creating the index of build {} (Unity {})",
        build.id(),
        build.unity
    ));

    let mut indexer = Indexer::new(&il2cpp, game_assembly as usize, dll.len())?;
    let assemblies = indexer.list_types()?;
    let mut types = (0..indexer.classes.len())
        .map(|id| {
            indexer.describe(id).map_err(|problem| {
                let class = indexer.classes[id].class;
                let name = il2cpp
                    .class_get_name(class)
                    .map_or_else(|_| "?".into(), |name| name.read());
                format!("type {name} (number {id}): {problem}")
            })
        })
        .collect::<Result<Vec<_>, _>>()?;

    let generic_code = generic_code::addresses(&dll, assemblies.len())?;
    count_sharers(&mut types, &generic_code);
    let api = GameApi {
        build,
        strings: indexer.strings.list,
        signatures: indexer.signatures.list,
        assemblies,
        types,
    };
    if !api.is_consistent() {
        return Err("the result contradicts itself, which is a bug in Patchbay".to_owned());
    }
    api.write(output)
        .map_err(|error| format!("cannot write {}: {error}", output.display()))?;
    log::info(&format!(
        "wrote {} in {:.1} s: {} assemblies, {} types, {} methods, {} generic instantiations",
        output.display(),
        started.elapsed().as_secs_f32(),
        api.assemblies.len(),
        api.types.len(),
        api.types.iter().map(|def| def.methods.len()).sum::<usize>(),
        generic_code.len(),
    ));
    Ok(())
}

/// The version is stored near the start of the file that lists the scenes.
fn unity_version(path: &Path) -> Result<String, String> {
    const VERSION_OFFSET: usize = 0x30;
    let mut start = [0; 96];
    std::fs::File::open(path)
        .and_then(|mut file| file.read_exact(&mut start))
        .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    CStr::from_bytes_until_nul(&start[VERSION_OFFSET..])
        .ok()
        .and_then(|text| text.to_str().ok())
        .filter(|text| text.starts_with(|first: char| first.is_ascii_digit()) && text.contains('.'))
        .map(str::to_owned)
        .ok_or_else(|| format!("{} does not name the Unity version", path.display()))
}

fn count_sharers(types: &mut [TypeDef], generic_code: &[u32]) {
    let mut users: HashMap<u32, u32> = HashMap::new();
    let plain = types
        .iter()
        .flat_map(|def| &def.methods)
        .map(|method| method.rva);
    for rva in plain
        .chain(generic_code.iter().copied())
        .filter(|&rva| rva != 0)
    {
        *users.entry(rva).or_default() += 1;
    }
    for method in types.iter_mut().flat_map(|def| &mut def.methods) {
        method.sharers = users.get(&method.rva).copied().unwrap_or(0);
    }
}

/// A list without duplicates that hands out positions.
struct Interner<T> {
    list: Vec<T>,
    ids: HashMap<T, u32>,
}

impl<T: Clone + Eq + std::hash::Hash> Interner<T> {
    fn new() -> Self {
        Self {
            list: Vec::new(),
            ids: HashMap::new(),
        }
    }

    fn id(&mut self, value: T) -> u32 {
        *self.ids.entry(value).or_insert_with_key(|value| {
            self.list.push(value.clone());
            self.list.len() as u32 - 1
        })
    }
}

/// A type before it is described.
struct Listed {
    class: Class,
    assembly: u32,
    /// Position in its assembly.
    index: u32,
}

struct Indexer<'a> {
    il2cpp: &'a Il2Cpp,
    code_base: usize,
    code_size: usize,
    header_size: i32,
    multicast_delegate: Class,
    strings: Interner<String>,
    signatures: Interner<TypeSig>,
    classes: Vec<Listed>,
    type_ids: HashMap<Class, TypeId>,
    /// Signatures already translated. IL2CPP uses the same `Type` pointer again and again.
    known_types: HashMap<Type, SigId>,
    /// Position of each generic parameter in its list, by [`Type::data`].
    positions: HashMap<usize, u16>,
}

impl<'a> Indexer<'a> {
    fn new(il2cpp: &'a Il2Cpp, code_base: usize, code_size: usize) -> Result<Self, String> {
        Ok(Self {
            il2cpp,
            code_base,
            code_size,
            header_size: il2cpp.object_header_size()? as i32,
            multicast_delegate: il2cpp.class_from_name(
                il2cpp.get_corlib()?,
                c"System",
                c"MulticastDelegate",
            )?,
            strings: Interner::new(),
            signatures: Interner::new(),
            classes: Vec::new(),
            type_ids: HashMap::new(),
            known_types: HashMap::new(),
            positions: HashMap::new(),
        })
    }

    /// Gives every type its id, so that signatures can refer to types that come later.
    fn list_types(&mut self) -> Result<Vec<Assembly>, String> {
        let il2cpp = self.il2cpp;
        let mut assemblies = Vec::new();
        for assembly in il2cpp.assemblies()? {
            let image = il2cpp.assembly_get_image(assembly)?;
            let name = il2cpp.image_get_name(image)?.read();
            let name = name.strip_suffix(".dll").unwrap_or(&name).to_owned();
            let count = il2cpp.image_get_class_count(image)?;
            let first_type = self.classes.len() as TypeId;
            for index in 0..count {
                let class = il2cpp.image_get_class(image, index)?;
                if self
                    .type_ids
                    .insert(class, self.classes.len() as TypeId)
                    .is_some()
                {
                    return Err(format!("{name} lists a type twice"));
                }
                self.classes.push(Listed {
                    class,
                    assembly: assemblies.len() as u32,
                    index: index as u32,
                });
            }
            let name = self.strings.id(name);
            assemblies.push(Assembly {
                name,
                first_type,
                type_count: count as u32,
            });
        }
        Ok(assemblies)
    }

    fn describe(&mut self, id: usize) -> Result<TypeDef, String> {
        let il2cpp = self.il2cpp;
        let Listed {
            class,
            assembly,
            index,
        } = self.classes[id];
        let parent = il2cpp.class_get_parent(class)?;
        let kind = if il2cpp.class_is_interface(class)? {
            TypeKind::Interface
        } else if il2cpp.class_is_enum(class)? {
            TypeKind::Enum
        } else if il2cpp.class_is_valuetype(class)? {
            TypeKind::Struct
        } else if parent == Some(self.multicast_delegate) {
            TypeKind::Delegate
        } else {
            TypeKind::Class
        };
        let is_value = matches!(kind, TypeKind::Enum | TypeKind::Struct);
        let is_generic = il2cpp.class_is_generic(class)?;
        let generics = if is_generic {
            self.generic_parameters(il2cpp.type_get_object(il2cpp.class_get_type(class)?)?)?
        } else {
            Vec::new()
        };
        let declaring = match il2cpp.class_get_declaring_type(class)? {
            Some(outer) => Some(self.type_id(outer)?),
            None => None,
        };

        let methods = il2cpp.list(class, Il2Cpp::class_get_methods)?;
        let positions: HashMap<Method, u32> = methods.iter().copied().zip(0..).collect();
        let position = |method: Option<Method>| match method {
            Some(method) => match positions.get(&method) {
                Some(&position) => Ok(Some(position)),
                None => Err("a property or event uses a method of another type".to_owned()),
            },
            None => Ok(None),
        };

        Ok(TypeDef {
            assembly,
            index,
            namespace: match declaring {
                Some(_) => self.strings.id(String::new()),
                None => self.strings.id(il2cpp.class_get_namespace(class)?.read()),
            },
            name: self.strings.id(il2cpp.class_get_name(class)?.read()),
            declaring,
            parent: parent
                .map(|parent| self.class_signature(parent))
                .transpose()?,
            interfaces: il2cpp
                .list(class, Il2Cpp::class_get_interfaces)?
                .into_iter()
                .map(|interface| self.class_signature(interface))
                .collect::<Result<_, _>>()?,
            flags: il2cpp.class_get_flags(class)?,
            kind,
            generics,
            size: if is_value && !is_generic {
                il2cpp.class_value_size(class, &mut 0)?
            } else {
                0
            },
            fields: il2cpp
                .list(class, Il2Cpp::class_get_fields)?
                .into_iter()
                .map(|field| self.field(field, is_value, is_generic))
                .collect::<Result<_, _>>()?,
            methods: methods
                .iter()
                .map(|&method| self.method(method, is_generic))
                .collect::<Result<_, _>>()?,
            properties: il2cpp
                .list(class, Il2Cpp::class_get_properties)?
                .into_iter()
                .map(|property| self.property(property, position))
                .collect::<Result<_, _>>()?,
            events: il2cpp
                .list(class, Il2Cpp::class_get_events)?
                .into_iter()
                .map(|event| self.event(event, class, position))
                .collect::<Result<_, _>>()?,
        })
    }

    fn field(
        &mut self,
        field: Field,
        in_value: bool,
        in_generic: bool,
    ) -> Result<FieldDef, String> {
        let il2cpp = self.il2cpp;
        let ty = il2cpp.field_get_type(field)?;
        let mut def = FieldDef {
            name: self.strings.id(il2cpp.field_get_name(field)?.read()),
            ty: self.signature(ty)?,
            flags: il2cpp.field_get_flags(field)? as u16,
            offset: -1,
            constant: None,
        };
        if def.is_literal() {
            def.constant = Some(self.constant(field, ty)?);
        } else if !in_generic {
            let header = if in_value && !def.is_static() {
                self.header_size
            } else {
                0
            };
            let offset = il2cpp.field_get_offset(field)? as i32;
            def.offset = if offset < 0 { -1 } else { offset - header };
        }
        Ok(def)
    }

    fn constant(&mut self, field: Field, ty: Type) -> Result<Constant, String> {
        let il2cpp = self.il2cpp;
        // Reads the value from metadata. No static constructor is involved for constants.
        let mut value = 0u64;
        il2cpp.field_static_get_value(field, &mut value)?;
        let mut kind = il2cpp.type_get_type(ty)?;
        if matches!(kind, element::VALUETYPE | element::GENERICINST) {
            let class = il2cpp.class_from_type(ty)?;
            if il2cpp.class_is_enum(class)? {
                kind = il2cpp.type_get_type(il2cpp.class_enum_basetype(class)?)?;
            }
        }
        Ok(match kind {
            element::I1 => Constant::Int((value as i8).into()),
            element::I2 => Constant::Int((value as i16).into()),
            element::I4 => Constant::Int((value as i32).into()),
            element::I8 => Constant::Int(value as i64),
            element::BOOLEAN | element::U1 => Constant::UInt((value as u8).into()),
            element::CHAR | element::U2 => Constant::UInt((value as u16).into()),
            element::U4 => Constant::UInt((value as u32).into()),
            element::U8 => Constant::UInt(value),
            element::R4 => Constant::Float(f32::from_bits(value as u32).into()),
            element::R8 => Constant::Float(f64::from_bits(value)),
            _ => match crate::il2cpp::Slot::from_slot(value) {
                None => Constant::Null,
                Some(text) if kind == element::STRING => {
                    Constant::Text(self.strings.id(il2cpp.string(text)?))
                }
                Some(_) => return Err(format!("a constant has the unknown type {kind:#x}")),
            },
        })
    }

    fn method(&mut self, method: Method, in_generic: bool) -> Result<MethodDef, String> {
        let il2cpp = self.il2cpp;
        let name = il2cpp.method_get_name(method)?.read();
        self.method_named(method, &name, in_generic)
            .map_err(|problem| format!("method {name}: {problem}"))
    }

    fn method_named(
        &mut self,
        method: Method,
        name: &str,
        in_generic: bool,
    ) -> Result<MethodDef, String> {
        let il2cpp = self.il2cpp;
        let is_generic = il2cpp.method_is_generic(method)?;
        let generics = if is_generic {
            self.generic_parameters(il2cpp.method_get_object(method, None)?)?
        } else {
            Vec::new()
        };
        let params = (0..il2cpp.method_get_param_count(method)?)
            .map(|index| {
                let ty = il2cpp.method_get_param(method, index)?;
                let name = il2cpp.method_get_param_name(method, index)?;
                Ok(Param {
                    name: self
                        .strings
                        .id(name.map(|name| name.read()).unwrap_or_default()),
                    ty: self.signature(ty)?,
                    flags: il2cpp.type_get_attrs(ty)? as u16,
                })
            })
            .collect::<Result<_, String>>()?;
        let mut impl_flags = 0;
        let flags = il2cpp.method_get_flags(method, &mut impl_flags)? as u16;
        let has_code = !is_generic && !in_generic && flags & flags::METHOD_ABSTRACT == 0;
        Ok(MethodDef {
            name: self.strings.id(name.to_owned()),
            params,
            ret: self.signature(il2cpp.method_get_return_type(method)?)?,
            flags,
            impl_flags: impl_flags as u16,
            generics,
            rva: if has_code {
                self.rva(method.code())?
            } else {
                0
            },
            sharers: 0,
        })
    }

    fn rva(&self, code: usize) -> Result<u32, String> {
        match code.wrapping_sub(self.code_base) {
            _ if code == 0 => Ok(0),
            // The image in memory is larger than the file, but code comes first.
            offset if offset < self.code_size => Ok(offset as u32),
            _ => Err("its code is outside GameAssembly.dll".to_owned()),
        }
    }

    fn property(
        &mut self,
        property: Property,
        position: impl Fn(Option<Method>) -> Result<Option<u32>, String>,
    ) -> Result<PropertyDef, String> {
        Ok(PropertyDef {
            name: self
                .strings
                .id(self.il2cpp.property_get_name(property)?.read()),
            getter: position(self.il2cpp.property_get_get_method(property)?)?,
            setter: position(self.il2cpp.property_get_set_method(property)?)?,
        })
    }

    fn event(
        &mut self,
        event: Event,
        class: Class,
        position: impl Fn(Option<Method>) -> Result<Option<u32>, String>,
    ) -> Result<EventDef, String> {
        if event.declaring_class() != class {
            return Err("this Unity version stores events differently".to_owned());
        }
        let [add, remove] = event.accessors();
        Ok(EventDef {
            name: self.strings.id(event.name()),
            add: position(add)?,
            remove: position(remove)?,
        })
    }

    /// Names of the generic parameters of a `System.Type` or `MethodInfo`. Asks the base library,
    /// because the C interface cannot tell them.
    fn generic_parameters(&mut self, member: crate::il2cpp::Object) -> Result<Vec<StrId>, String> {
        let il2cpp = self.il2cpp;
        let parameters = il2cpp.elements(il2cpp.invoke(member, c"GetGenericArguments")?)?;
        let mut names = Vec::with_capacity(parameters.len());
        for (expected, parameter) in parameters.into_iter().enumerate() {
            let ty = il2cpp.class_get_type(il2cpp.class_from_system_type(parameter)?)?;
            if usize::from(self.generic_position(ty)?) != expected {
                return Err("the order of its generic parameters is unclear".to_owned());
            }
            let name = il2cpp.type_get_name(ty)?;
            names.push(self.strings.id(name.read()));
            il2cpp.free(name)?;
        }
        Ok(names)
    }

    /// Position of a generic parameter. Names are no help here: a nested type may have a parameter
    /// with the same name as one of the outer type.
    fn generic_position(&mut self, parameter: Type) -> Result<u16, String> {
        if let Some(&position) = self.positions.get(&parameter.data()) {
            return Ok(position);
        }
        let il2cpp = self.il2cpp;
        let reflected = il2cpp.type_get_object(parameter)?;
        let position = il2cpp.invoke(reflected, c"get_GenericParameterPosition")?;
        let position = unsafe { *il2cpp.object_unbox(position)? };
        let position =
            u16::try_from(position).map_err(|_| "a generic parameter has no position")?;
        self.positions.insert(parameter.data(), position);
        Ok(position)
    }

    fn type_id(&self, class: Class) -> Result<TypeId, String> {
        self.type_ids.get(&class).copied().ok_or_else(|| {
            let name = self.il2cpp.class_get_name(class).map(|name| name.read());
            format!(
                "it uses {}, which no assembly lists",
                name.unwrap_or_default()
            )
        })
    }

    fn class_signature(&mut self, class: Class) -> Result<SigId, String> {
        self.signature(self.il2cpp.class_get_type(class)?)
    }

    fn signature(&mut self, ty: Type) -> Result<SigId, String> {
        if let Some(&id) = self.known_types.get(&ty) {
            return Ok(id);
        }
        let mut sig = self.signature_ignoring_ref(ty)?;
        if self.il2cpp.type_is_byref(ty)? {
            sig = TypeSig::ByRef(self.signatures.id(sig));
        }
        let id = self.signatures.id(sig);
        self.known_types.insert(ty, id);
        Ok(id)
    }

    fn signature_ignoring_ref(&mut self, ty: Type) -> Result<TypeSig, String> {
        Ok(match self.il2cpp.type_get_type(ty)? {
            element::VOID => TypeSig::Void,
            element::BOOLEAN => TypeSig::Bool,
            element::CHAR => TypeSig::Char,
            element::I1 => TypeSig::I8,
            element::U1 => TypeSig::U8,
            element::I2 => TypeSig::I16,
            element::U2 => TypeSig::U16,
            element::I4 => TypeSig::I32,
            element::U4 => TypeSig::U32,
            element::I8 => TypeSig::I64,
            element::U8 => TypeSig::U64,
            element::R4 => TypeSig::F32,
            element::R8 => TypeSig::F64,
            element::I => TypeSig::IntPtr,
            element::U => TypeSig::UIntPtr,
            element::STRING => TypeSig::String,
            element::OBJECT => TypeSig::Object,
            element::TYPEDBYREF => TypeSig::TypedReference,
            element::FNPTR => TypeSig::FunctionPointer,
            element::CLASS | element::VALUETYPE => {
                TypeSig::Named(self.type_id(self.il2cpp.class_from_type(ty)?)?)
            }
            element::GENERICINST => {
                let (definition, arguments) = ty.generic();
                let definition = self.type_id(self.il2cpp.class_from_type(definition)?)?;
                let arguments = arguments
                    .iter()
                    .map(|&argument| self.signature(argument))
                    .collect::<Result<_, _>>()?;
                TypeSig::Generic(definition, arguments)
            }
            element::SZARRAY => TypeSig::Array(self.signature(ty.element())?),
            element::PTR => TypeSig::Pointer(self.signature(ty.element())?),
            element::ARRAY => {
                let (element, rank) = ty.array_shape();
                TypeSig::MultiArray(self.signature(element)?, rank)
            }
            element::VAR => TypeSig::TypeParam(self.generic_position(ty)?),
            element::MVAR => TypeSig::MethodParam(self.generic_position(ty)?),
            other => return Err(format!("it uses a type of the unknown kind {other:#x}")),
        })
    }
}

/// ECMA-335 `ELEMENT_TYPE_*`, returned by `il2cpp_type_get_type`.
mod element {
    pub const VOID: u32 = 0x01;
    pub const BOOLEAN: u32 = 0x02;
    pub const CHAR: u32 = 0x03;
    pub const I1: u32 = 0x04;
    pub const U1: u32 = 0x05;
    pub const I2: u32 = 0x06;
    pub const U2: u32 = 0x07;
    pub const I4: u32 = 0x08;
    pub const U4: u32 = 0x09;
    pub const I8: u32 = 0x0a;
    pub const U8: u32 = 0x0b;
    pub const R4: u32 = 0x0c;
    pub const R8: u32 = 0x0d;
    pub const STRING: u32 = 0x0e;
    pub const PTR: u32 = 0x0f;
    pub const VALUETYPE: u32 = 0x11;
    pub const CLASS: u32 = 0x12;
    pub const VAR: u32 = 0x13;
    pub const ARRAY: u32 = 0x14;
    pub const GENERICINST: u32 = 0x15;
    pub const TYPEDBYREF: u32 = 0x16;
    pub const I: u32 = 0x18;
    pub const U: u32 = 0x19;
    pub const FNPTR: u32 = 0x1b;
    pub const OBJECT: u32 = 0x1c;
    pub const SZARRAY: u32 = 0x1d;
    pub const MVAR: u32 = 0x1e;
}
