using System.Runtime.InteropServices;
using Patchbay.Internal;

namespace Patchbay.Runtime;

// The structures here mirror crates/loader/src/host.rs and crates/detour. Change both together.

/// <summary>UTF-16 text owned by the caller.</summary>
[StructLayout(LayoutKind.Sequential)]
internal unsafe struct Text
{
    public char* Start;
    public nuint Length;

    public override readonly string ToString() => new(Start, 0, (int)Length);
}

/// <summary>The registers of one call of a hooked function.</summary>
[StructLayout(LayoutKind.Sequential)]
internal unsafe struct CallFrame
{
    public fixed ulong Int[4];
    public fixed ulong Float[4];
    /// <summary>The fifth and later slots.</summary>
    public ulong* Stack;
    public ulong ResultInt;
    public ulong ResultFloat;
}

[StructLayout(LayoutKind.Sequential)]
internal unsafe struct HookInfo
{
    public uint Id;
    public uint ProblemLength;
    public nint Original;
    public fixed byte Problem[256];
}

/// <summary>What the loader offers.</summary>
[StructLayout(LayoutKind.Sequential)]
internal unsafe struct HostApi
{
    public const uint Version = 1;

    public uint Size;
    public uint Abi;
    public nint GameAssembly;
    public delegate* unmanaged[Cdecl]<uint, Text, Text, void> Log;
    public delegate* unmanaged[Cdecl]<byte*, nint> Il2CppExport;
    public delegate* unmanaged[Cdecl]<nint, ulong*, nuint, CallResult*, void> Call;
    public delegate* unmanaged[Cdecl]<nint, nint, delegate* unmanaged[Cdecl]<nint, CallFrame*, uint>, HookInfo*, uint> InstallHook;
    public delegate* unmanaged[Cdecl]<uint, uint> RemoveHook;
}

/// <summary>The loader, as the rest of the runtime uses it.</summary>
internal static unsafe class Host
{
    static HostApi* api;

    public static nint GameAssembly => api->GameAssembly;

    public static void Use(HostApi* host) => api = host;

    public static void Log(ModLog.Level level, string source, string text)
    {
        fixed (char* from = source, message = text)
            api->Log((uint)level, new Text { Start = from, Length = (nuint)source.Length }, new Text { Start = message, Length = (nuint)text.Length });
    }

    public static nint Export(string name)
    {
        nint text = Marshal.StringToCoTaskMemUTF8(name);
        try
        {
            return api->Il2CppExport((byte*)text);
        }
        finally
        {
            Marshal.FreeCoTaskMem(text);
        }
    }

    /// <summary>Redirects a native function. Returns the address that still runs the original.</summary>
    /// <exception cref="InvalidOperationException">The function cannot be hooked; the message says why.</exception>
    public static nint InstallHook(nint function, nint context, delegate* unmanaged[Cdecl]<nint, CallFrame*, uint> dispatcher)
    {
        HookInfo info;
        return api->InstallHook(function, context, dispatcher, &info) == 0
            ? info.Original
            : throw new InvalidOperationException(Marshal.PtrToStringUTF8((nint)info.Problem, (int)info.ProblemLength));
    }
}
