//! The part of IL2CPP's C interface that index mode needs, with typed handles.
//!
//! Every call goes through [`patchbay_detour::call`]: loading a type can throw, and a C++ exception
//! that reaches a Rust frame would end the process without a word in the log.

use core::ffi::{CStr, c_char, c_void};
use patchbay_detour::CallResult;
use std::ffi::CString;
use windows_sys::Win32::System::LibraryLoader::GetProcAddress;

/// A value that fits into one register.
pub trait Slot: Sized {
    fn into_slot(self) -> u64;
    /// `None` if IL2CPP returned null where it has to return something.
    fn from_slot(slot: u64) -> Option<Self>;
}

macro_rules! handles {
    ($($name:ident)*) => {$(
        /// Never null.
        #[repr(transparent)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub struct $name(usize);

        impl Slot for $name {
            fn into_slot(self) -> u64 {
                self.0 as u64
            }

            fn from_slot(slot: u64) -> Option<Self> {
                (slot != 0).then_some(Self(slot as usize))
            }
        }
    )*};
}

handles!(Domain Assembly Image Class Type Field Method Property Event Object Text Chars);

impl<T: Slot> Slot for Option<T> {
    fn into_slot(self) -> u64 {
        self.map_or(0, T::into_slot)
    }

    fn from_slot(slot: u64) -> Option<Self> {
        Some(T::from_slot(slot))
    }
}

impl<T> Slot for *mut T {
    fn into_slot(self) -> u64 {
        self as u64
    }

    fn from_slot(slot: u64) -> Option<Self> {
        Some(slot as *mut T)
    }
}

impl Slot for &CStr {
    fn into_slot(self) -> u64 {
        self.as_ptr() as u64
    }

    fn from_slot(_: u64) -> Option<Self> {
        None
    }
}

impl Slot for usize {
    fn into_slot(self) -> u64 {
        self as u64
    }

    fn from_slot(slot: u64) -> Option<Self> {
        Some(slot as usize)
    }
}

// The upper bits of the register are undefined for small results.
impl Slot for u32 {
    fn into_slot(self) -> u64 {
        self.into()
    }

    fn from_slot(slot: u64) -> Option<Self> {
        Some(slot as u32)
    }
}

impl Slot for bool {
    fn into_slot(self) -> u64 {
        self.into()
    }

    fn from_slot(slot: u64) -> Option<Self> {
        Some(slot as u8 != 0)
    }
}

impl Slot for () {
    fn into_slot(self) -> u64 {
        0
    }

    fn from_slot(_: u64) -> Option<Self> {
        Some(())
    }
}

macro_rules! exports {
    ($($name:ident($($arg:ident: $ty:ty),*) -> $ret:ty;)*) => {
        /// One method per exported function, named without the `il2cpp_` prefix.
        pub struct Il2Cpp {
            /// Not one of the methods, because their error handling needs it.
            format_exception: *const c_void,
            $($name: *const c_void,)*
        }

        impl Il2Cpp {
            /// # Safety
            /// `game_assembly` must be the module of an initialised IL2CPP runtime. The value may
            /// only be used on a thread attached to it.
            pub unsafe fn load(game_assembly: *mut c_void) -> Result<Self, String> {
                let find = |name: &str| {
                    let exported = CString::new(name).expect("names have no zero bytes");
                    unsafe { GetProcAddress(game_assembly, exported.as_ptr().cast()) }
                        .map(|function| function as *const c_void)
                        .ok_or_else(|| format!("the game does not export {name}"))
                };
                Ok(Self {
                    format_exception: find("il2cpp_format_exception")?,
                    $($name: find(concat!("il2cpp_", stringify!($name)))?,)*
                })
            }

            $(pub fn $name(&self $(, $arg: $ty)*) -> Result<$ret, String> {
                // At least four slots, as `call` demands.
                let args = [$($arg.into_slot(),)* 0, 0, 0, 0];
                let mut result = CallResult::EMPTY;
                unsafe { patchbay_detour::call(self.$name, args.as_ptr(), args.len(), &mut result) };
                if let Some(exception) = Object::from_slot(result.exception as u64) {
                    return Err(format!("il2cpp_{}: {}", stringify!($name), self.describe(exception)));
                }
                <$ret>::from_slot(result.int)
                    .ok_or_else(|| format!("il2cpp_{} returned nothing", stringify!($name)))
            })*
        }
    };
}

exports! {
    array_length(array: Object) -> u32;
    array_object_header_size() -> u32;
    assembly_get_image(assembly: Assembly) -> Image;
    class_enum_basetype(class: Class) -> Type;
    class_from_name(image: Image, namespace: &CStr, name: &CStr) -> Class;
    class_from_system_type(reflected: Object) -> Class;
    class_from_type(ty: Type) -> Class;
    class_get_declaring_type(class: Class) -> Option<Class>;
    class_get_events(class: Class, cursor: *mut usize) -> Option<Event>;
    class_get_fields(class: Class, cursor: *mut usize) -> Option<Field>;
    class_get_flags(class: Class) -> u32;
    class_get_interfaces(class: Class, cursor: *mut usize) -> Option<Class>;
    class_get_method_from_name(class: Class, name: &CStr, arguments: u32) -> Method;
    class_get_methods(class: Class, cursor: *mut usize) -> Option<Method>;
    class_get_name(class: Class) -> Text;
    class_get_namespace(class: Class) -> Text;
    class_get_parent(class: Class) -> Option<Class>;
    class_get_properties(class: Class, cursor: *mut usize) -> Option<Property>;
    class_get_type(class: Class) -> Type;
    class_is_enum(class: Class) -> bool;
    class_is_generic(class: Class) -> bool;
    class_is_interface(class: Class) -> bool;
    class_is_valuetype(class: Class) -> bool;
    class_value_size(class: Class, align: *mut u32) -> u32;
    domain_get() -> Domain;
    domain_get_assemblies(domain: Domain, count: *mut usize) -> *mut Assembly;
    field_get_flags(field: Field) -> u32;
    field_get_name(field: Field) -> Text;
    field_get_offset(field: Field) -> usize;
    field_get_type(field: Field) -> Type;
    field_static_get_value(field: Field, value: *mut u64) -> ();
    free(memory: Text) -> ();
    gc_disable() -> ();
    get_corlib() -> Image;
    image_get_class(image: Image, index: usize) -> Class;
    image_get_class_count(image: Image) -> usize;
    image_get_name(image: Image) -> Text;
    method_get_flags(method: Method, implementation: *mut u32) -> u32;
    method_get_name(method: Method) -> Text;
    method_get_object(method: Method, class: Option<Class>) -> Object;
    method_get_param(method: Method, index: u32) -> Type;
    method_get_param_count(method: Method) -> u32;
    method_get_param_name(method: Method, index: u32) -> Option<Text>;
    method_get_return_type(method: Method) -> Type;
    method_is_generic(method: Method) -> bool;
    object_get_class(object: Object) -> Class;
    object_header_size() -> u32;
    object_unbox(object: Object) -> *mut i32;
    property_get_get_method(property: Property) -> Option<Method>;
    property_get_name(property: Property) -> Text;
    property_get_set_method(property: Property) -> Option<Method>;
    runtime_invoke(method: Method, this: Object, arguments: *mut u64, exception: *mut u64) -> Option<Object>;
    string_chars(text: Object) -> Chars;
    string_length(text: Object) -> u32;
    type_get_attrs(ty: Type) -> u32;
    type_get_name(ty: Type) -> Text;
    type_get_object(ty: Type) -> Object;
    type_get_type(ty: Type) -> u32;
    type_is_byref(ty: Type) -> bool;
}

impl Il2Cpp {
    pub fn assemblies(&self) -> Result<Vec<Assembly>, String> {
        let mut count = 0;
        let first = self.domain_get_assemblies(self.domain_get()?, &mut count)?;
        Ok(unsafe { core::slice::from_raw_parts(first, count) }.to_vec())
    }

    /// Runs one of the `class_get_...` iterators to its end.
    pub fn list<T>(
        &self,
        class: Class,
        next: fn(&Self, Class, *mut usize) -> Result<Option<T>, String>,
    ) -> Result<Vec<T>, String> {
        let mut cursor = 0;
        let mut items = Vec::new();
        while let Some(item) = next(self, class, &mut cursor)? {
            items.push(item);
        }
        Ok(items)
    }

    /// Calls a C# instance method without parameters. Only for the base library: anything that
    /// touches the engine crashes, because the engine does not exist yet.
    pub fn invoke(&self, object: Object, name: &CStr) -> Result<Object, String> {
        let method = self.class_get_method_from_name(self.object_get_class(object)?, name, 0)?;
        let mut exception = 0;
        let result = self.runtime_invoke(method, object, core::ptr::null_mut(), &mut exception)?;
        if let Some(exception) = Object::from_slot(exception) {
            return Err(format!("{name:?}: {}", self.describe(exception)));
        }
        result.ok_or_else(|| format!("{name:?} returned null"))
    }

    /// The elements of a C# array of references.
    pub fn elements(&self, array: Object) -> Result<Vec<Object>, String> {
        let first = array.0 + self.array_object_header_size()? as usize;
        let count = self.array_length(array)? as usize;
        Ok(unsafe { core::slice::from_raw_parts(first as *const Object, count) }.to_vec())
    }

    pub fn string(&self, text: Object) -> Result<String, String> {
        let (chars, len) = (self.string_chars(text)?, self.string_length(text)?);
        let units = unsafe { core::slice::from_raw_parts(chars.0 as *const u16, len as usize) };
        Ok(String::from_utf16_lossy(units))
    }

    fn describe(&self, exception: Object) -> String {
        let mut text = [0u8; 512];
        // Leaves the last byte alone: IL2CPP does not terminate a message that fills the buffer.
        let args = [
            exception.into_slot(),
            text.as_mut_ptr() as u64,
            text.len() as u64 - 1,
            0,
        ];
        let mut result = CallResult::EMPTY;
        unsafe {
            patchbay_detour::call(
                self.format_exception,
                args.as_ptr(),
                args.len(),
                &mut result,
            );
        }
        match CStr::from_bytes_until_nul(&text) {
            Ok(text) if result.exception.is_null() => text.to_string_lossy().into_owned(),
            _ => "an exception that cannot be displayed".to_owned(),
        }
    }
}

impl Text {
    pub fn read(self) -> String {
        unsafe { CStr::from_ptr(self.0 as *const c_char) }
            .to_string_lossy()
            .into_owned()
    }
}

// What follows has no exported accessor. The layouts are those of `il2cpp-runtime-metadata.h` and
// `il2cpp-class-internals.h`; they have been the same since Unity 2021.

/// `Il2CppGenericClass`, as far as it is needed.
#[repr(C)]
struct GenericClass {
    definition: Type,
    arguments: *const GenericArguments,
}

#[repr(C)]
struct GenericArguments {
    count: u32,
    first: *const Type,
}

/// `Il2CppArrayType`, as far as it is needed.
#[repr(C)]
struct ArrayShape {
    element: Type,
    rank: u8,
}

#[repr(C)]
struct EventInfo {
    name: Text,
    ty: Type,
    parent: Class,
    /// Null if there is none.
    add: usize,
    remove: usize,
}

impl Type {
    /// First field of `Il2CppType`. What it means depends on the kind of type. For generic
    /// parameters it identifies the parameter.
    pub fn data(self) -> usize {
        unsafe { *(self.0 as *const usize) }
    }

    /// Element of an array with one dimension, or target of a pointer.
    pub fn element(self) -> Type {
        Type(self.data())
    }

    pub fn array_shape(self) -> (Type, u8) {
        let shape = unsafe { &*(self.data() as *const ArrayShape) };
        (shape.element, shape.rank)
    }

    /// Definition and arguments of a generic type.
    pub fn generic(self) -> (Type, &'static [Type]) {
        unsafe {
            let class = &*(self.data() as *const GenericClass);
            let arguments = &*class.arguments;
            (
                class.definition,
                core::slice::from_raw_parts(arguments.first, arguments.count as usize),
            )
        }
    }
}

impl Method {
    /// Address of the code, zero if there is none. First field of `MethodInfo`.
    pub fn code(self) -> usize {
        unsafe { *(self.0 as *const usize) }
    }
}

impl Event {
    pub fn name(self) -> String {
        self.info().name.read()
    }

    pub fn declaring_class(self) -> Class {
        self.info().parent
    }

    pub fn accessors(self) -> [Option<Method>; 2] {
        [self.info().add, self.info().remove].map(|method| Method::from_slot(method as u64))
    }

    fn info(self) -> &'static EventInfo {
        unsafe { &*(self.0 as *const EventInfo) }
    }
}
