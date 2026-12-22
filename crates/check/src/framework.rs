//! Which parts of .NET a mod may use, and where the others lead.
//!
//! .NET has no walls inside a process, so this list is one of the walls of the sandbox. What is not on
//! it is refused: a part of .NET that was forgotten here must cost an author a question, not a player a
//! surprise. The same names apply to the game's own copy of .NET in `Il2CppSystem`, which can do the
//! same things.

use crate::dotnet;
use crate::types::{Sig, Ty, has_pointer, uses_pointers};
use patchbay_clr::{MemberSig, Type};
use patchbay_core::sandbox::WayOut::{self, Dynamic, Files, Native, Network, Process};

enum Rule {
    /// Nothing about it is special.
    Free,
    /// Mentioning it is enough.
    Closed(WayOut),
    /// Only these members are free. Mentioning the type is. `*` stands for the rest of a name.
    Only(&'static [&'static str], WayOut),
    /// All members are free but these.
    Except(&'static [&'static str], WayOut),
}
use Rule::{Closed, Except, Free, Only};

/// Namespaces in which everything is free that [`type_rule`] does not name.
const FREE_NAMESPACES: &[&str] = &[
    "System",
    "System.Buffers",
    "System.Buffers.Binary",
    "System.Buffers.Text",
    "System.Collections",
    "System.Collections.Concurrent",
    "System.Collections.Frozen",
    "System.Collections.Generic",
    "System.Collections.Immutable",
    "System.Collections.ObjectModel",
    "System.Collections.Specialized",
    "System.Diagnostics.CodeAnalysis",
    "System.Diagnostics.Contracts",
    "System.Globalization",
    "System.IO.Compression",
    "System.IO.Pipelines",
    "System.Linq",
    "System.Numerics",
    "System.Numerics.Tensors",
    "System.Runtime.ConstrainedExecution",
    "System.Runtime.Intrinsics",
    "System.Runtime.Intrinsics.Arm",
    "System.Runtime.Intrinsics.Wasm",
    "System.Runtime.Intrinsics.X86",
    "System.Runtime.Versioning",
    "System.Text",
    "System.Text.Encodings.Web",
    "System.Text.Json",
    "System.Text.Json.Nodes",
    "System.Text.Json.Serialization",
    "System.Text.RegularExpressions",
    "System.Text.Unicode",
    "System.Threading",
    "System.Threading.Channels",
    "System.Threading.Tasks",
    "System.Threading.Tasks.Dataflow",
    "System.Threading.Tasks.Sources",
    "System.Timers",
    "System.Xml",
    "System.Xml.Linq",
    "System.Xml.XPath",
];

/// Where everything below these leads. The first match counts.
const NAMESPACES: &[(&str, WayOut)] = &[
    ("System.Net", Network),
    ("System.IO.Pipes", Network),
    ("System.ServiceModel", Network),
    ("System.IO.Ports", Native),
    ("System.IO", Files),
    // Keys are kept by Windows.
    ("System.Security.Cryptography", Files),
    ("System.Security.AccessControl", Files),
    ("System.Data", Files),
    ("System.Configuration", Files),
    ("System.Runtime.InteropServices", Native),
    ("Microsoft.Win32.SafeHandles", Native),
    ("Microsoft.Win32", Files),
    ("Microsoft.VisualBasic", Process),
    ("System.CodeDom", Process),
    ("System.ServiceProcess", Process),
];

/// Members with "Unsafe" in their name that are not about memory.
const HARMLESS_UNSAFE: &[&str] = &[
    "AwaitUnsafeOnCompleted",
    "UnsafeOnCompleted",
    "UnsafeQueueUserWorkItem",
    "UnsafeRegister",
    "UnsafeStart",
    "get_UnsafeRelaxedJsonEscaping",
];

/// Types of the compiler services that generated and ordinary code uses.
const COMPILER_TYPES: &[&str] = &[
    "Async",
    "CallConv",
    "ConditionalWeakTable`",
    "Configured",
    "DefaultInterpolatedStringHandler",
    "FormattableStringFactory",
    "IAsync",
    "ICriticalNotifyCompletion",
    "INotifyCompletion",
    "IStrongBox",
    "ITuple",
    "InlineArray",
    "IsConst",
    "IsExternalInit",
    "IsVolatile",
    "MethodImplOptions",
    "PoolingAsync",
    "RuntimeFeature",
    "RuntimeWrappedException",
    "StrongBox`",
    "SwitchExpressionException",
    "TaskAwaiter",
    "ValueTaskAwaiter",
    "YieldAwaitable",
];

fn type_rule(namespace: &str, name: &str) -> Rule {
    let starts = |starts: &[&str]| starts.iter().any(|start| name.starts_with(start));
    let is = |names: &[&str]| names.contains(&name);
    // Attributes only describe. Those that make .NET do something are named here.
    if name.ends_with("Attribute") {
        return match name {
            "UnsafeAccessorAttribute"
            | "UnsafeAccessorTypeAttribute"
            | "DynamicDependencyAttribute"
            | "IgnoresAccessChecksToAttribute"
            | "TypeForwardedToAttribute" => Closed(Dynamic),
            "UnmanagedCallersOnlyAttribute" | "LibraryImportAttribute" => Closed(Native),
            // These take what they need from types and members given as text.
            _ if namespace.starts_with("System.ComponentModel.") => Closed(Dynamic),
            "DefaultValueAttribute" => Only(&[], Dynamic),
            "TypeConverterAttribute" | "TypeDescriptionProviderAttribute" => Closed(Dynamic),
            // It adds types that `json.rs` would not see.
            "JsonDerivedTypeAttribute" => Closed(Dynamic),
            _ => Free,
        };
    }
    match namespace {
        "System" => match name {
            "Activator" | "AppDomain" => Only(&[], Dynamic),
            "AppContext" => Only(&["get_TargetFrameworkName", "TryGetSwitch"], Dynamic),
            // Everything else about it changes the console of the game, or leads to what is behind it.
            "Console" => Only(&["Write", "WriteLine"], Process),
            "Delegate" | "MulticastDelegate" => {
                Except(&["DynamicInvoke", "CreateDelegate"], Dynamic)
            }
            "Environment" => Only(
                &[
                    "get_NewLine",
                    "get_TickCount",
                    "get_TickCount64",
                    "get_ProcessorCount",
                    "get_CurrentManagedThreadId",
                    "get_HasShutdownStarted",
                    "get_StackTrace",
                    "get_OSVersion",
                    "get_Version",
                    "get_Is64BitProcess",
                    "get_Is64BitOperatingSystem",
                    "Exit",
                ],
                Files,
            ),
            // What a type is, but not the way to its members or to types by name.
            "Type" => Only(
                &[
                    "EmptyTypes",
                    "Equals",
                    "GetArrayRank",
                    "GetElementType",
                    "GetEnum*",
                    "GetGenericArguments",
                    "GetGenericTypeDefinition",
                    "GetHashCode",
                    "GetInterface",
                    "GetInterfaces",
                    "GetTypeCode",
                    "GetTypeFromHandle",
                    "Is*",
                    "MakeArrayType",
                    "ToString",
                    "get_Assembly",
                    "get_AssemblyQualifiedName",
                    "get_Attributes",
                    "get_BaseType",
                    "get_ContainsGenericParameters",
                    "get_DeclaringType",
                    "get_FullName",
                    "get_GenericParameterPosition",
                    "get_GenericTypeArguments",
                    "get_HasElementType",
                    "get_Is*",
                    "get_Name",
                    "get_Namespace",
                    "op_Equality",
                    "op_Inequality",
                ],
                Dynamic,
            ),
            "RuntimeTypeHandle" | "RuntimeMethodHandle" | "RuntimeFieldHandle" | "ModuleHandle" => {
                Only(
                    &["Equals", "GetHashCode", "op_Equality", "op_Inequality"],
                    Native,
                )
            }
            "TypedReference" | "ArgIterator" | "RuntimeArgumentHandle" => Closed(Native),
            _ => Free,
        },
        "System.IO" => match name {
            "Stream"
            | "MemoryStream"
            | "BufferedStream"
            | "BinaryReader"
            | "BinaryWriter"
            | "TextReader"
            | "TextWriter"
            | "StringReader"
            | "StringWriter"
            | "StreamReader"
            | "StreamWriter"
            | "FileAccess"
            | "FileMode"
            | "FileShare"
            | "FileOptions"
            | "FileAttributes"
            | "SeekOrigin"
            | "SearchOption"
            | "MatchCasing"
            | "MatchType"
            | "HandleInheritability"
            | "UnixFileMode"
            | "EnumerationOptions" => Free,
            // What only plays with text. `GetFullPath` asks Windows, even about other computers.
            "Path" => Only(
                &[
                    "AltDirectorySeparatorChar",
                    "ChangeExtension",
                    "Combine",
                    "DirectorySeparatorChar",
                    "EndsInDirectorySeparator",
                    "GetDirectoryName",
                    "GetExtension",
                    "GetFileName",
                    "GetFileNameWithoutExtension",
                    "GetInvalidFileNameChars",
                    "GetInvalidPathChars",
                    "GetPathRoot",
                    "HasExtension",
                    "IsPathFullyQualified",
                    "IsPathRooted",
                    "Join",
                    "PathSeparator",
                    "TrimEndingDirectorySeparator",
                    "TryJoin",
                    "VolumeSeparatorChar",
                ],
                Files,
            ),
            "UnmanagedMemoryStream" | "UnmanagedMemoryAccessor" => Closed(Native),
            _ if name.ends_with("Exception") => Free,
            _ => Closed(Files),
        },
        "System.IO.Compression" if starts(&["ZipFile"]) => Closed(Files),
        "System.Net" if name == "WebUtility" => Free,
        "System.Web" if name == "HttpUtility" => Free,
        "System.ComponentModel" => match name {
            _ if starts(&["INotifyProperty", "PropertyChang"]) => Free,
            "EventHandlerList"
            | "CancelEventArgs"
            | "CancelEventHandler"
            | "AsyncCompletedEventArgs"
            | "ListSortDirection"
            | "IComponent"
            | "Win32Exception" => Free,
            _ => Closed(Dynamic),
        },
        "System.Diagnostics" => match name {
            // It starts another program.
            "Debugger" => Except(&["Launch"], Process),
            "Stopwatch"
            | "Debug"
            | "StackTrace"
            | "StackFrame"
            | "UnreachableException"
            | "DebuggableAttribute+DebuggingModes"
            | "DebuggerBrowsableState" => Free,
            // `Listeners` leads to objects that write files.
            "Trace" => Except(&["get_Listeners", "Refresh"], Files),
            _ if starts(&["Process", "ThreadStartInfo"]) => Closed(Process),
            _ if starts(&["FileVersionInfo", "EventLog"]) || name.contains("Listener") => {
                Closed(Files)
            }
            _ => Closed(Dynamic),
        },
        "System.Drawing"
            if is(&[
                "Color",
                "KnownColor",
                "Point",
                "PointF",
                "Size",
                "SizeF",
                "Rectangle",
                "RectangleF",
            ]) =>
        {
            Free
        }
        "System.Reflection" => match name {
            "BindingFlags" | "MemberTypes" | "ProcessorArchitecture" => Free,
            "AssemblyName" => Except(&["GetAssemblyName", "set_CodeBase"], Files),
            "Assembly" => Only(
                &[
                    "GetExecutingAssembly",
                    "GetName",
                    "get_FullName",
                    "GetManifestResourceStream",
                    "GetManifestResourceNames",
                    "GetManifestResourceInfo",
                    "ToString",
                    "Equals",
                    "GetHashCode",
                    "op_Equality",
                    "op_Inequality",
                ],
                Dynamic,
            ),
            "MemberInfo" | "MethodInfo" | "MethodBase" | "FieldInfo" | "PropertyInfo"
            | "ParameterInfo" => Only(
                &["get_Name", "ToString", "op_Equality", "op_Inequality"],
                Dynamic,
            ),
            "CustomAttributeExtensions" => Free,
            _ if name.ends_with("Exception") => Free,
            _ => Closed(Dynamic),
        },
        // The data itself says which class of .NET is to read it.
        "System.Resources" => match name {
            _ if name.ends_with("Exception") || name == "UltimateResourceFallbackLocation" => Free,
            _ => Closed(Dynamic),
        },
        "System.Runtime" => match name {
            "GCSettings" | "GCLatencyMode" | "GCLargeObjectHeapCompactionMode" | "JitInfo" => Free,
            _ if name.ends_with("Exception") => Free,
            "ProfileOptimization" => Closed(Files),
            _ => Closed(Dynamic),
        },
        "System.Runtime.ExceptionServices" if name == "ExceptionDispatchInfo" => Free,
        "System.Runtime.CompilerServices" => match name {
            "Unsafe" => Closed(Native),
            "RuntimeHelpers" => Only(
                &[
                    "InitializeArray",
                    "CreateSpan",
                    "GetHashCode",
                    "Equals",
                    "GetObjectValue",
                    "GetSubArray",
                    "EnsureSufficientExecutionStack",
                    "TryEnsureSufficientExecutionStack",
                    "IsReferenceOrContainsReferences",
                    // Only `fixed` uses it, and then the pointers count.
                    "get_OffsetToStringData",
                ],
                Native,
            ),
            _ if starts(COMPILER_TYPES) => Free,
            _ => Closed(Dynamic),
        },
        "System.Runtime.InteropServices" => match name {
            // Only words for attributes to use.
            "ClassInterfaceType" | "ComInterfaceType" | "DllImportSearchPath" => Free,
            "CharSet"
            | "CallingConvention"
            | "LayoutKind"
            | "UnmanagedType"
            | "VarEnum"
            | "OSPlatform"
            | "Architecture"
            | "RuntimeInformation"
            | "ExternalException"
            | "COMException"
            | "SEHException"
            | "CollectionsMarshal"
            | "ImmutableCollectionsMarshal" => Free,
            "MemoryMarshal" => Only(
                &[
                    "AsBytes",
                    "Cast",
                    "Read",
                    "TryRead",
                    "Write",
                    "TryWrite",
                    "ToEnumerable",
                    "TryGetArray",
                    "TryGetString",
                    "CreateFromPinnedArray",
                ],
                Native,
            ),
            _ => Closed(Native),
        },
        "System.Runtime.Serialization" => match name {
            "ISerializable"
            | "IDeserializationCallback"
            | "SerializationInfo"
            | "SerializationInfoEnumerator"
            | "SerializationEntry"
            | "StreamingContext"
            | "StreamingContextStates"
            | "SerializationException" => Free,
            _ => Closed(Dynamic),
        },
        "System.Security"
            if is(&[
                "SecurityException",
                "VerificationException",
                "SecurityRuleSet",
                "SecureString",
            ]) =>
        {
            Free
        }
        "System.Security.Permissions" if is(&["SecurityAction"]) => Free,
        // What calculates. The rest keeps keys in Windows, or finds its classes by name.
        "System.Security.Cryptography"
            if starts(&[
                "Aes",
                "ChaCha20",
                "Cryptographic",
                "CryptoStream",
                "HKDF",
                "HMAC",
                "Hash",
                "ICryptoTransform",
                "Incremental",
                "Keyed",
                "KeySizes",
                "Kmac",
                "MD5",
                "Rfc2898",
                "SHA",
                "Shake",
                "SymmetricAlg",
            ]) && !name.contains("Cng")
                || is(&["CipherMode", "PaddingMode", "RandomNumberGenerator"]) =>
        {
            Free
        }
        "System.Threading" => match name {
            // With a name they are shared with other programs.
            "Mutex" | "Semaphore" | "EventWaitHandle" => {
                Except(&["OpenExisting", "TryOpenExisting"], Process)
            }
            "WaitHandle" => Except(
                &[
                    "get_Handle",
                    "set_Handle",
                    "get_SafeWaitHandle",
                    "set_SafeWaitHandle",
                    "SignalAndWait",
                ],
                Native,
            ),
            "MutexAcl" | "SemaphoreAcl" | "EventWaitHandleAcl" => Closed(Process),
            "ThreadPool" => Except(&["BindHandle"], Native),
            "Overlapped"
            | "NativeOverlapped"
            | "PreAllocatedOverlapped"
            | "ThreadPoolBoundHandle"
            | "IOCompletionCallback" => Closed(Native),
            _ => Free,
        },
        // These give the properties of any type. What `JsonSerializer` gets is checked in `json.rs`.
        "System.Text.Json" if name == "JsonSerializerOptions" => {
            Except(&["GetConverter", "GetTypeInfo", "TryGetTypeInfo"], Dynamic)
        }
        "System.Text.Json.Serialization" if name == "JsonSerializerContext" => Closed(Dynamic),
        "System.Xml" => match name {
            "XmlUrlResolver" | "XmlSecureResolver" => Closed(Files),
            "XmlResolver" => Except(&["get_FileSystemResolver"], Files),
            _ => Free,
        },
        // Typically reached as `Dictionary<TKey, TValue>` and the like, never by itself.
        _ if FREE_NAMESPACES.contains(&namespace) => Free,
        _ => {
            let is_below = |start: &str| {
                namespace
                    .strip_prefix(start)
                    .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
            };
            Closed(
                NAMESPACES
                    .iter()
                    .find(|(start, _)| is_below(start))
                    .map_or(Dynamic, |(_, way)| *way),
            )
        }
    }
}

/// ``System.Collections.Generic.List`1+Enumerator`` → the namespace and the name with outer types.
fn split(full_name: &str) -> (&str, &str) {
    let outer = full_name.split('+').next().unwrap_or(full_name);
    match outer.rfind('.') {
        Some(at) => (&full_name[..at], &full_name[at + 1..]),
        None => ("", full_name),
    }
}

fn rule(full_name: &str) -> Rule {
    let (namespace, name) = split(full_name);
    // A nested type follows the one around it.
    let outer = name.split('+').next().unwrap_or(name);
    match type_rule(namespace, name) {
        Closed(way) if outer != name => match type_rule(namespace, outer) {
            Closed(_) => Closed(way),
            _ => Free,
        },
        Free if outer != name => match type_rule(namespace, outer) {
            Closed(way) => Closed(way),
            _ => Free,
        },
        rule => rule,
    }
}

/// Where a type leads that a mod may not even mention.
pub fn type_way_out(full_name: &str) -> Option<WayOut> {
    match rule(full_name) {
        Closed(way) => Some(way),
        _ => None,
    }
}

/// The same for a type that is sure to be one of .NET. What it does not offer to everybody has not been
/// looked at.
pub fn known_type_way_out(full_name: &str) -> Option<WayOut> {
    type_way_out(full_name).or_else(|| dotnet::find(full_name).is_none().then_some(Dynamic))
}

/// Where a member leads. `declaring` is the type the reference names, which may only inherit the
/// member.
pub fn member_way_out(
    declaring: &str,
    name: &str,
    signature: &MemberSig<patchbay_clr::TypeName>,
) -> Option<WayOut> {
    let is_listed = |names: &[&str]| {
        names.iter().any(|listed| {
            listed
                .strip_suffix('*')
                .map_or(*listed == name, |start| name.starts_with(start))
        })
    };
    let own = match rule(declaring) {
        Closed(way) => return Some(way),
        Only(free, way) if !is_listed(free) => Some(way),
        Except(special, way) if is_listed(special) => Some(way),
        _ => None,
    };
    let method = match signature {
        MemberSig::Field(ty) => return own.or(has_pointer(ty).then_some(Native)),
        MemberSig::Method(method) => method,
    };
    let (namespace, ty) = split(declaring);
    match (declaring, name) {
        // `new T()` and `where T : new()`.
        ("System.Activator", "CreateInstance")
            if method.params.is_empty() && method.generic_count == 1 =>
        {
            None
        }
        // `x.GetType()`, unlike `Type.GetType("...")`.
        ("System.Type", "GetType") if method.params.is_empty() => None,
        // The code itself shows whether these get the memory they claim, see `flow.rs`.
        ("System.Span`1" | "System.ReadOnlySpan`1", ".ctor") => None,
        ("System.IO.StreamReader" | "System.IO.StreamWriter", ".ctor") if takes_text(method) => {
            Some(Files)
        }
        // Things with a name are shared with other programs.
        (
            "System.Threading.Mutex"
            | "System.Threading.Semaphore"
            | "System.Threading.EventWaitHandle",
            ".ctor",
        ) if method.params.contains(&Type::String) => Some(Process),
        // It would find objects after the runtime has let go of their memory.
        ("System.WeakReference" | "System.WeakReference`1", ".ctor")
            if method.params.contains(&Type::Bool) =>
        {
            Some(Native)
        }
        // Another class than the default one, by its name.
        (_, "Create") if namespace == "System.Security.Cryptography" && takes_text(method) => {
            Some(Dynamic)
        }
        // It leads to files and addresses named in the document.
        (_, "set_XmlResolver") => Some(Files),
        ("System.ComponentModel.DefaultValueAttribute", ".ctor") if method.params.len() == 1 => {
            None
        }
        (_, "Load" | "Save" | "Create" | "LoadAsync" | "SaveAsync")
            if namespace.starts_with("System.Xml") && takes_text(method) =>
        {
            Some(Files)
        }
        (_, ".ctor")
            if takes_text(method)
                && ["XmlTextReader", "XmlTextWriter", "XPathDocument"].contains(&ty) =>
        {
            Some(Files)
        }
        (_, "CompileToAssembly") => Some(Files),
        // The type is only known when it runs.
        ("System.Text.Json.JsonSerializer", _) if method.params.iter().any(is_type) => {
            Some(Dynamic)
        }
        _ if own.is_some() => own,
        _ if name.contains("Unsafe") && !HARMLESS_UNSAFE.contains(&name) => Some(Native),
        _ if uses_pointers(method) => Some(Native),
        _ => None,
    }
}

fn is_type(ty: &Ty) -> bool {
    ty.unmodified()
        .name()
        .is_some_and(|name| &*name.name == "System.Type")
}

/// Whether the first argument is text, such as a path.
fn takes_text(method: &Sig) -> bool {
    method.params.first().map(Ty::unmodified) == Some(&Type::String)
}

#[cfg(test)]
mod tests {
    use super::*;
    use patchbay_clr::MethodSig;

    fn call(ty: &str, name: &str, params: Vec<Ty>) -> Option<WayOut> {
        member_way_out(
            ty,
            name,
            &MemberSig::Method(MethodSig::new(false, Type::Void, params)),
        )
    }

    #[test]
    fn unknown_parts_are_closed() {
        assert_eq!(type_way_out("System.Something.New"), Some(Dynamic));
        assert_eq!(type_way_out("System.NewThing"), None);
        assert_eq!(known_type_way_out("System.NewThing"), Some(Dynamic));
        assert_eq!(
            known_type_way_out("System.Collections.Generic.List`1+Enumerator"),
            None
        );
        assert_eq!(type_way_out("System.IO.NewKindOfFile"), Some(Files));
        assert_eq!(type_way_out("System.Net.Http.HttpClient"), Some(Network));
        assert_eq!(
            type_way_out("System.Network.Thing"),
            Some(Dynamic),
            "a namespace ends at a dot"
        );
        assert_eq!(
            type_way_out("Microsoft.CSharp.RuntimeBinder.Binder"),
            Some(Dynamic)
        );
    }

    #[test]
    fn ordinary_code_needs_nothing() {
        for ty in [
            "System.Collections.Generic.List`1+Enumerator",
            "System.Linq.Enumerable",
            "System.Runtime.CompilerServices.AsyncTaskMethodBuilder`1",
            "System.IO.MemoryStream",
            "System.Diagnostics.DebuggableAttribute+DebuggingModes",
            "System.Runtime.InteropServices.DllImportSearchPath",
            "System.Environment+SpecialFolder",
        ] {
            assert_eq!(type_way_out(ty), None, "{ty}");
        }
        assert_eq!(call("System.Environment", "get_NewLine", vec![]), None);
        assert_eq!(call("System.Type", "GetType", vec![]), None);
        assert_eq!(
            call("System.IO.StreamReader", ".ctor", vec![Type::Object]),
            None
        );
        assert_eq!(
            call(
                "System.Threading.CancellationToken",
                "UnsafeRegister",
                vec![]
            ),
            None
        );
        let encoder = "System.Text.Encodings.Web.JavaScriptEncoder";
        assert_eq!(call(encoder, "get_UnsafeRelaxedJsonEscaping", vec![]), None);
    }

    #[test]
    fn members_decide_for_mixed_types() {
        assert_eq!(
            call(
                "System.Environment",
                "GetEnvironmentVariable",
                vec![Type::String]
            ),
            Some(Files)
        );
        assert_eq!(
            call("System.Type", "GetType", vec![Type::String]),
            Some(Dynamic)
        );
        assert_eq!(
            call("System.IO.StreamReader", ".ctor", vec![Type::String]),
            Some(Files)
        );
        assert_eq!(
            call("System.Xml.Linq.XDocument", "Load", vec![Type::String]),
            Some(Files)
        );
        assert_eq!(
            call(
                "System.Buffer",
                "MemoryCopy",
                vec![Type::pointer(Type::Void)]
            ),
            Some(Native)
        );
        assert_eq!(
            call("System.Runtime.Intrinsics.Vector128", "LoadUnsafe", vec![]),
            Some(Native)
        );
        assert_eq!(
            call("System.Delegate", "DynamicInvoke", vec![]),
            Some(Dynamic)
        );
        assert_eq!(call("System.Type", "get_IsEnum", vec![]), None);
        assert_eq!(call("System.Type", "GetMethods", vec![]), Some(Dynamic));
        assert_eq!(call("System.IO.Path", "Combine", vec![Type::String]), None);
        assert_eq!(
            call("System.IO.Path", "GetFullPath", vec![Type::String]),
            Some(Files)
        );
        assert_eq!(
            call("System.Threading.Mutex", ".ctor", vec![Type::Bool]),
            None
        );
        assert_eq!(
            call(
                "System.Threading.Mutex",
                ".ctor",
                vec![Type::Bool, Type::String]
            ),
            Some(Process)
        );
        assert_eq!(
            call("System.Xml.XmlDocument", "set_XmlResolver", vec![]),
            Some(Files)
        );
        assert_eq!(
            call("System.Security.Cryptography.SHA256", "HashData", vec![]),
            None
        );
        assert_eq!(
            call("System.Security.Cryptography.RSA", "Create", vec![]),
            Some(Files)
        );
        assert_eq!(call("System.Console", "WriteLine", vec![]), None);
        assert_eq!(
            call("System.Console", "OpenStandardInput", vec![]),
            Some(Process)
        );
    }
}
