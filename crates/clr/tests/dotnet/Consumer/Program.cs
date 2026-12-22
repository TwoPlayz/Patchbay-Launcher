// Written like a mod: uses the emitted assembly through the C# compiler, then runs it.

using System;
using System.Collections.Generic;
using System.Linq;
using System.Reflection;
using System.Runtime.InteropServices;
using Game;
using Patchbay.Interop;

static void Equal<T>(T expected, T actual)
{
    if (!EqualityComparer<T>.Default.Equals(expected, actual))
        throw new Exception($"expected {expected}, got {actual}");
}

static string Last() => Recorder.Calls[^1];

var player = new Player(new ObjectPointer(42));
var position = new Vector { x = 1, y = 2, z = 3 };

Recorder.Result = 77;
Equal(77, player.Move("left", ref position));
Equal("Game.Player#0 on 42 String=left ref Vector=Game.Vector", Last());
player.Reset();
Equal("Game.Player#1 on 42", Last());
Recorder.Result = Player.State.Dead;
Equal(Player.State.Dead, player.Reset(Player.State.Playing));
Equal("Game.Player#2 on 42 State=Playing Int64=12", Last());

Recorder.Result = true;
var other = "o";
Equal(true, Player.TryFind(5, out var found, ref other));
Equal(1, found);
Equal("Game.Player#3 on null ref Int32=5 ref Int32=0 ref String=o", Last());

Recorder.Result = new[] { "r" };
Equal("r", player.Many([1], new double[1, 1], [], 9, 'c', null!, 8)[0]);
Equal("Game.Player#4 on 42 Int32[]=System.Int32[] Double[,]=System.Double[,] "
    + "List`1=System.Collections.Generic.List`1[Game.Player[]] IntPtr=9 Char=c Object= UInt64=8", Last());

player.Score = 1234;
Equal(1234, player.Score);
player.Died += () => { };

Equal(1, Player.Count());
Equal(unchecked((-1 + 8 + 9 - 128 + 127 + 128 + 1_000_000 + int.MinValue) * 3 + 2), Player.Mix());
Equal(55.75, Player.Deep());
Equal("it's \U0001f3b8 \u00e9", Player.Title());
Equal(3, Player.Indirect());
Equal(3, Player.Counter);

// Constants are copied into this program by the compiler.
Equal(true, Player.Bool);
Equal('\u20ac', Player.Char);
Equal((sbyte)-5, Player.SByte);
Equal((short)-300, Player.Short);
Equal((ushort)65000, Player.UShort);
Equal(int.MinValue, Player.Int);
Equal(uint.MaxValue, Player.UInt);
Equal(long.MinValue, Player.Long);
Equal(ulong.MaxValue, Player.ULong);
Equal(1.5f, Player.Float);
Equal(-2.25, Player.Double);
Equal("h\u00e9llo \U0001f3b8", Player.Text);
Equal(null, Player.Nothing);
Equal((byte)200, (byte)Player.State.Dead);
Equal(typeof(byte), Enum.GetUnderlyingType(typeof(Player.State)));

Equal(16, Marshal.SizeOf<Vector>());
Equal(16, System.Runtime.CompilerServices.Unsafe.SizeOf<Vector>());
Equal(BitConverter.SingleToUInt32Bits(1f), position.bits);

Player boss = new Boss(new ObjectPointer(1));
Equal((nint)1, boss.Pointer);
var box = new Box<string>(new ObjectPointer(3));
Recorder.Result = "opened";
Equal("opened", box.Open("key"));
Equal("Game.Box`1[System.String]#0 on 3 String=key", Last());
Equal(0, new Box<string>.Lid<int>(new ObjectPointer(3)).pair.Value);

Callback callback = (Action<int>)(_ => { });
Equal(true, callback.Target is Action<int>);
INamed named = new Named();
Equal("plain", named.GetName());

var assembly = typeof(Player).Assembly;
Equal(new Version(1, 2, 3, 4), assembly.GetName().Version);
Equal(new string('a', 64), assembly.GetCustomAttribute<GameBuildAttribute>()!.GameAssembly);
Equal(7, typeof(Player).GetCustomAttribute<GameTypeAttribute>()!.Index);
Equal("<Score>", typeof(Player).GetProperty("Score")!.GetCustomAttribute<OriginalNameAttribute>()!.Name);
Equal(true, typeof(Player).GetMethod("TryFind")!.GetParameters()[0].IsIn);
Equal("where,position", string.Join(',', typeof(Player).GetMethod("Move")!.GetParameters().Select(p => p.Name)));

Console.WriteLine("consumer ok");
