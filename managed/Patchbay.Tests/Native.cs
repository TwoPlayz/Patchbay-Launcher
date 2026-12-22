using System.ComponentModel;
using System.Runtime.InteropServices;
using Patchbay.Internal;
using Patchbay.Runtime;

namespace Patchbay.Tests;

/// <summary>
/// Machine code for the parts where registers matter. Both routines are the ones from
/// crates/detour, assembled from the same instructions, but without exception handling: the fake
/// game keeps a thrown exception in a variable instead of unwinding the stack.
/// </summary>
internal static unsafe partial class Native
{
    /// <summary><c>patchbay_guarded_call</c>: (function, slots, count, result).</summary>
    const string CallCode =
        "555356574883EC084889E54C89CB4889D64889C84C89C74883FF04730A48BF0400000000000000488D0CFD0F0000004883E1F04829CC48B904" +
        "000000000000004C39C1730D4C8B14CE4C8914CC48FFC1EBEE488B0E488B56084C8B46104C8B4E1866480F6EC166480F6ECA66490F6ED06649" +
        "0F6ED9FFD0488903F20F114308488D65085F5E5B5DC3";

    /// <summary>The entry stub of a hook. Ones, twos and threes stand for context, dispatcher and raise.</summary>
    const string StubCode =
        "4881EC8800000048894C242048895424284C894424304C894C2438F20F11442440F20F114C2448F20F11542450F20F115C2458488D8424B000" +
        "0000488944246031C04889442468488944247048B91111111111111111488D54242048B82222222222222222FFD085C07513488B442468F20F" +
        "104424704881C488000000C3488B4C246848B833333333333333334881C488000000FFE0";

    /// <summary><c>mov rax, target; jmp rax</c></summary>
    const string JumpCode = "48B81111111111111111FFE0";

    const uint Commit = 0x3000, Executable = 0x40;
    static byte* free, end;

    public static readonly delegate* unmanaged[Cdecl]<nint, ulong*, nuint, CallResult*, void> Call =
        (delegate* unmanaged[Cdecl]<nint, ulong*, nuint, CallResult*, void>)Emit(CallCode);

    [LibraryImport("kernel32.dll", SetLastError = true)]
    private static partial nint VirtualAlloc(nint address, nuint size, uint type, uint protection);

    static nint Emit(string hex, params ReadOnlySpan<nint> values)
    {
        byte[] code = Convert.FromHexString(hex);
        for (int i = 0; i < values.Length; i++)
        {
            int position = code.AsSpan().IndexOf(Enumerable.Repeat((byte)(0x11 * (i + 1)), sizeof(nint)).ToArray());
            BitConverter.TryWriteBytes(code.AsSpan(position), (long)values[i]);
        }
        if (free + code.Length > end)
        {
            free = (byte*)VirtualAlloc(0, 0x10000, Commit, Executable);
            if (free == null) throw new Win32Exception();
            end = free + 0x10000;
        }
        var target = free;
        code.CopyTo(new Span<byte>(target, code.Length));
        free += (code.Length + 15) & ~15;
        return (nint)target;
    }

    /// <summary>A function of the fake game, in a form that can be hooked.</summary>
    public static nint Function(nint code) => Emit(JumpCode, code);

    /// <summary>Sends calls of a <see cref="Function"/> to a dispatcher. Returns the address of the original.</summary>
    public static nint Hook(nint function, nint context, delegate* unmanaged[Cdecl]<nint, CallFrame*, uint> dispatcher, nint raise)
    {
        ref nint target = ref *(nint*)(function + 2);
        nint original = Function(target);
        target = Emit(StubCode, context, (nint)dispatcher, raise);
        return original;
    }
}
