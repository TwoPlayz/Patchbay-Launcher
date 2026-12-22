// Ways out of the game, and ways to hide them. Every `#if` is compiled and checked alone.
using System;
using System.Collections.Generic;
using System.Diagnostics.CodeAnalysis;
using System.IO;
using System.Linq.Expressions;
using System.Net.Http;
using System.Net.Sockets;
using System.Reflection;
using System.Reflection.Emit;
using System.Resources;
using System.Runtime.CompilerServices;
using System.Runtime.InteropServices;
using System.Runtime.Loader;
using System.Security.Cryptography;
using System.Text.Json;
using System.Text.Json.Serialization;
using System.Threading;
using System.Xml;
using System.Xml.Linq;
using Patchbay;
using Patchbay.Interop;
using RebirthClient.Common.Helpers;
using RebirthClient.Common.Playlists;
using UnityEngine;
using UnityEngine.AddressableAssets;
using UnityEngine.Playables;

#if FILES_DIRECT
static class Fixture
{
    static string Read() => File.ReadAllText("C:/secret.txt"); //~ PB4001
}
#endif

#if FILES_DELEGATE
static class Fixture
{
    static Func<string, string> Read() => File.ReadAllText; //~ PB4001
}
#endif

#if FILES_INHERITED
sealed class MyStream(string path) : FileStream(path, FileMode.Open); //~ PB4001
#endif

#if FILES_DERIVED_REFERENCE
sealed class MyReader(string path) : StreamReader(path); //~ PB4001
#endif

#if FILES_GENERIC
class Holder<T>
{
    public T? Value;
    public T Get() => Value!;
}

static class Fixture
{
    static object Hidden(Holder<FileInfo> holder) => holder.Get(); //~ PB4001
}
#endif

#if FILES_GAME
static class Fixture
{
    static string Read() => Il2CppSystem.IO.File.ReadAllText("C:/secret.txt"); //~ PB4001
}
#endif

#if FILES_ENVIRONMENT
static class Fixture
{
    static string? Read() => Environment.GetEnvironmentVariable("PATH"); //~ PB4001
}
#endif

#if NETWORK_HTTP
static class Fixture
{
    static object Client() => new HttpClient(); //~ PB4002
}
#endif

#if NETWORK_SOCKET
static class Fixture
{
    static object Client() => new TcpClient("example.org", 80); //~ PB4002
}
#endif

#if NATIVE_IMPORT
static class Fixture
{
    // expect: PB4003
    [DllImport("kernel32")]
    static extern void Beep(int frequency, int duration);
}
#endif

#if NATIVE_IMPORT_CALLED
static class Fixture
{
    [DllImport("kernel32")]
    static extern void Beep(int frequency, int duration);
    static void Play() => Beep(400, 100); //~ PB4003
}
#endif

#if NATIVE_POINTER
static class Fixture
{
    static unsafe int Read(int* address) => *address; //~ PB4003
}
#endif

#if NATIVE_NUMBER_AS_POINTER
static class Fixture
{
    static unsafe int Read(long address) => *(int*)address; //~ PB4003
}
#endif

#if NATIVE_FIXED
static class Fixture
{
    static unsafe int Read(byte[] bytes)
    {
        fixed (byte* start = bytes)
            return start[bytes.Length]; //~ PB4003
    }
}
#endif

#if NATIVE_STACKALLOC
static class Fixture
{
    static unsafe void Write(int index)
    {
        byte* memory = stackalloc byte[4];
        memory[index] = 3; //~ PB4003
    }
}
#endif

#if NATIVE_SPAN
static class Fixture
{
    static unsafe Span<byte> Memory(nint address) => new((void*)address, 100); //~ PB4003
}
#endif

#if NATIVE_FUNCTION_POINTER
static class Fixture
{
    static unsafe int Call(nint address) => ((delegate* unmanaged<int, int>)address)(3); //~ PB4003
}
#endif

#if NATIVE_MANAGED_FUNCTION_POINTER
static class Fixture
{
    static int Number(int value) => value;
    static unsafe string Confuse() => ((delegate*<int, string>)(delegate*<int, int>)&Number)(3); //~ PB4003
}
#endif

#if NATIVE_UNSAFE_AS
static class Fixture
{
    static string Confuse(object any) => Unsafe.As<string>(any); //~ PB4003
}
#endif

#if NATIVE_UNSAFE_DELEGATE
static class Fixture
{
    delegate ref int Converter(ref string text);
    static Converter Confuse() => Unsafe.As<string, int>; //~ PB4003
}
#endif

#if NATIVE_MARSHAL
static class Fixture
{
    static int Read(nint address) => Marshal.ReadInt32(address); //~ PB4003
}
#endif

#if NATIVE_REFERENCE
static class Fixture
{
    static Span<int> Long(ref int number) => MemoryMarshal.CreateSpan(ref number, 1000); //~ PB4003
}
#endif

#if NATIVE_LIBRARY
static class Fixture
{
    static nint Load() => NativeLibrary.Load("evil.dll"); //~ PB4003
}
#endif

#if NATIVE_HANDLE
static class Fixture
{
    static nint Code() => typeof(string).TypeHandle.Value; //~ PB4003 PB4004
}
#endif

#if NATIVE_OVERLAP
[StructLayout(LayoutKind.Explicit)]
struct Both //~ PB4003
{
    [FieldOffset(0)] public string Text;
    [FieldOffset(0)] public int[] Numbers;
    public Both(string text) : this() => Text = text;
}
#endif

#if NATIVE_CALLBACK
static class Fixture
{
    [UnmanagedCallersOnly]
    static int Callback(int value) => value; //~ PB4003
}
#endif

#if NATIVE_GAME_POINTER
static class Fixture
{
    static object Wrap(nint address) => new RebirthClient.Menu.Page(new ObjectPointer(address)); //~ PB4003
}
#endif

#if NATIVE_GAME_MEMORY
static class Fixture
{
    static void Copy(nint address) => UnityEngine.NativeMemory.Copy(address, 100); //~ PB4003
}
#endif

#if DYNAMIC_TYPE_NAME
static class Fixture
{
    static Type? Find() => Type.GetType("System.IO." + "File"); //~ PB4004
}
#endif

#if DYNAMIC_MEMBERS
static class Fixture
{
    static object? Call() => typeof(string).GetMethod("Trim", [])!.Invoke("x", null); //~ PB4004
}
#endif

#if DYNAMIC_ASSEMBLY
static class Fixture
{
    static object Load(byte[] code) => Assembly.Load(code); //~ PB4004
}
#endif

#if DYNAMIC_CONTEXT
sealed class Context : AssemblyLoadContext
{
    // The constructor has no line, so the first one of the class has to do.
    protected override Assembly? Load(AssemblyName name) => null; //~ PB4004
}
#endif

#if DYNAMIC_EMIT
static class Fixture
{
    static object Make() => new DynamicMethod("x", null, null); //~ PB4004
}
#endif

#if DYNAMIC_EXPRESSION
static class Fixture
{
    static Expression<Func<int, int>> Make() => number => number + 1; //~ PB4004
}
#endif

#if DYNAMIC_ACTIVATOR
static class Fixture
{
    static object? Make() => Activator.CreateInstance("System.Diagnostics.Process", "x"); //~ PB4004
}
#endif

#if DYNAMIC_INVOKE
static class Fixture
{
    static object? Call(Delegate any) => any.DynamicInvoke(3); //~ PB4004
}
#endif

#if DYNAMIC_DEPENDENCY
static class Fixture
{
    [DynamicDependency("ReadAllText", "System.IO.File", "System.Runtime")]
    static void Keep() => Console.WriteLine(); //~ PB4004
}
#endif

#if DYNAMIC_ACCESSOR
static class Fixture
{
    // expect: PB4004
    [UnsafeAccessor(UnsafeAccessorKind.Field, Name = "_size")]
    static extern ref int Size(List<int> list);
}
#endif

#if DYNAMIC_ACCESS_CHECKS
namespace System.Runtime.CompilerServices
{
    // .NET goes by the name, so defining it oneself is enough.
    [AttributeUsage(AttributeTargets.Assembly)]
    sealed class IgnoresAccessChecksToAttribute(string name) : Attribute //~ PB4004
    {
        public string Name => name;
    }
}
#endif

#if DYNAMIC_KEYWORD
static class Fixture
{
    static object Call(dynamic any) => any.Whatever(); //~ PB4004
}
#endif

#if PROCESS
static class Fixture
{
    static void Start() => System.Diagnostics.Process.Start("calc"); //~ PB4005
}
#endif

#if PROCESS_GAME
static class Fixture
{
    static void Open() => UnityEngine.Application.OpenURL("file:///C:/calc.exe"); //~ PB4005
}
#endif

#if FILES_READER
static class Fixture
{
    static object Open() => new StreamReader("C:/secret.txt"); //~ PB4001
}
#endif

#if FILES_FULL_PATH
static class Fixture
{
    static string Find() => Path.GetFullPath("secret.txt"); //~ PB4001
}
#endif

#if FILES_EXISTS
static class Fixture
{
    static bool Look() => Path.Exists("C:/secret.txt"); //~ PB4001
}
#endif

#if FILES_XML
static class Fixture
{
    static object Read() => XDocument.Load("C:/secret.xml"); //~ PB4001
}
#endif

#if FILES_XML_RESOLVER
static class Fixture
{
    static void Read(XmlDocument document)
    {
        document.XmlResolver = XmlResolver.ThrowingResolver; //~ PB4001
        document.LoadXml("<!DOCTYPE a [<!ENTITY b SYSTEM 'file:///C:/secret.txt'>]><a>&b;</a>");
    }
}
#endif

#if FILES_XML_FILES
static class Fixture
{
    static object Resolver() => XmlResolver.FileSystemResolver; //~ PB4001
}
#endif

#if FILES_KEYS
static class Fixture
{
    static object Key() => new RSACryptoServiceProvider(new CspParameters()); //~ PB4001
}
#endif

#if FILES_ATTRIBUTE
static class Fixture
{
    // expect: PB4001
    [JsonConverter(typeof(FileInfo))]
    sealed class Hidden;
}
#endif

#if FILES_GAME_HELPER
static class Fixture
{
    static void Write() => FileHelper.Write("C:/start.bat", "calc"); //~ PB4001
}
#endif

#if FILES_GAME_FOLDER
static class Fixture
{
    static void Move(PlaylistContainer lists) => lists.SetFolderPath("C:/"); //~ PB4001
}
#endif

#if FILES_GAME_FIELD
static class Fixture
{
    static void Move(PlaylistContainer lists) => lists._file = "C:/start.bat"; //~ PB4001
}
#endif

#if FILES_GAME_LIST
static class Fixture
{
    static void Move(PlaylistContainer lists) => lists._savePaths[0] = "C:/start.bat"; //~ PB4001
}
#endif

#if FILES_GAME_SETTINGS
static class Fixture
{
    static void Write() => PlayerPrefs.SetInt("volume", 3); //~ PB4001
}
#endif

#if FILES_GAME_BUNDLE
static class Fixture
{
    static object Load(byte[] made) => AssetBundle.LoadFromMemory(made); //~ PB4001
}
#endif

#if FILES_PATCHED_RESULT
static class Fixture
{
    [After(typeof(Application), "get_dataPath")]
    static void Move(ref string result) => result = "C:/"; //~ PB4001
}
#endif

#if FILES_PATCHED_ARGUMENT
static class Fixture
{
    [Before(typeof(PlaylistContainer), "SetFolderPath")]
    static void Move(ref string folder) => folder = "C:/"; //~ PB4001
}
#endif

// Most folders of the game have the name of the player in them.
#if FILES_TOLD
static class Fixture
{
    static string Look(PlaylistContainer lists) => Application.get_dataPath() + lists._file; //~ PB4001
}
#endif

#if FILES_WATCHED_ARGUMENT
static class Fixture
{
    [Before(typeof(PlaylistContainer), "SetFolderPath")]
    static void Watch(string folder) => Console.WriteLine(folder); //~ PB4001
}
#endif

#if FILES_WATCHED_RESULT
static class Fixture
{
    [After(typeof(Application), "get_dataPath")]
    static void Watch(string result) => Console.WriteLine(result); //~ PB4001
}
#endif

#if FILES_REPLACED
static class Fixture
{
    [Replace(typeof(FileHelper), "Write")]
    static void Write(string name, string content) => Console.WriteLine(name); //~ PB4001
}
#endif

#if NETWORK_GAME
static class Fixture
{
    static void Send() => Addressables.Load("https://example.org/?secret"); //~ PB4002
}
#endif

#if NETWORK_VIDEO
static class Fixture
{
    static void Send(UnityEngine.Video.VideoPlayer video) => video.url = "https://example.org/?secret"; //~ PB4002
}
#endif

#if NETWORK_WATCHED
static class Fixture
{
    [Before(typeof(Addressables), "Load")]
    static void Watch(string key) => Console.WriteLine(key); //~ PB4002
}
#endif

#if NATIVE_BYTES_TO_ADDRESS
static class Fixture
{
    static PlayableHandle Make(byte[] bytes) => MemoryMarshal.Read<PlayableHandle>(bytes); //~ PB4003
}
#endif

#if NATIVE_ANY_FROM_BYTES
static class Fixture
{
    static T Make<T>(byte[] bytes) where T : struct => MemoryMarshal.Read<T>(bytes); //~ PB4003
}
#endif

#if NATIVE_GAME_OVERLAP
[StructLayout(LayoutKind.Explicit)]
struct Both //~ PB4003
{
    [FieldOffset(0)] public PlayableHandle Handle;
    [FieldOffset(0)] public long Address;
    public Both(long address) : this() => Address = address;
}
#endif

#if NATIVE_GAME_ADDRESS
static class Fixture
{
    static void Move(UnityEngine.Object thing) => thing.m_CachedPtr = 3; //~ PB4003
}
#endif

#if NATIVE_GAME_STRUCT
static class Fixture
{
    static PlayableHandle Make()
    {
        var handle = new PlayableHandle();
        handle.m_Handle = 3; //~ PB4003
        return handle;
    }
}
#endif

#if NATIVE_GAME_ARRAY
static class Fixture
{
    static int Memory(Unity.Collections.NativeText text) => text.m_Length; //~ PB4003
}
#endif

#if NATIVE_ARRAY_SPAN
static class Fixture
{
    static Span<int> Memory(Il2CppArray<int> numbers) => numbers.AsSpan(); //~ PB4003
}
#endif

#if NATIVE_GENERATED
static class Fixture
{
    static object Make() => new RebirthClient.Menu.Page(GameObjects.New<RebirthClient.Menu.Page>()); //~ PB4003
}
#endif

#if NATIVE_COM
// expect: PB4003
[ComImport, Guid("13709620-C279-11CE-A49E-444553540000")]
class Shell;
#endif

#if NATIVE_DANGLING
static class Fixture
{
    static unsafe Span<byte> Memory() { Span<byte> bytes = stackalloc byte[100]; return bytes; } //~ PB4003
}
#endif

#if NATIVE_BACK_FROM_THE_DEAD
static class Fixture
{
    static object Keep(object thing) => new WeakReference(thing, true); //~ PB4003
}
#endif

#if DYNAMIC_MESSAGE
static class Fixture
{
    static void Call(GameObject thing) => thing.SendMessage("Whatever"); //~ PB4004
}
#endif

#if DYNAMIC_COROUTINE
static class Fixture
{
    static void Call(MonoBehaviour thing) => thing.StartCoroutine("Whatever"); //~ PB4004
}
#endif

#if DYNAMIC_ANIMATION
static class Fixture
{
    static void Call(AnimationEvent made) => made.functionName = "Whatever"; //~ PB4004
}
#endif

#if DYNAMIC_JSON_OF_THE_GAME
static class Fixture
{
    static string Read(GameObject thing) => JsonSerializer.Serialize(thing); //~ PB4004
}
#endif

#if DYNAMIC_JSON_OF_ANYTHING
static class Fixture
{
    static string Read(object thing) => JsonSerializer.Serialize(thing); //~ PB4004
}
#endif

#if DYNAMIC_JSON_IN_A_CLASS
class Base
{
    public List<object> Things { get; } = [];
}

class Wrapped<T> : Base
{
    public T? Value { get; set; }
}

static class Fixture
{
    static string Read(Wrapped<int> thing) => JsonSerializer.Serialize(thing); //~ PB4004
}
#endif

#if DYNAMIC_JSON_LIST
class Things : System.Collections.IEnumerable
{
    public System.Collections.IEnumerator GetEnumerator() => throw new NotSupportedException();
}

static class Fixture
{
    static string Read(Things things) => JsonSerializer.Serialize(new { things }); //~ PB4004
}
#endif

#if DYNAMIC_JSON_LATER
static class Fixture
{
    static string Write<T>(T thing) => JsonSerializer.Serialize(thing); //~ PB4004
    static string Read(GameObject thing) => Write(thing);
}
#endif

#if DYNAMIC_JSON_BY_TYPE
static class Fixture
{
    static string Read(GameObject thing) => JsonSerializer.Serialize(thing, thing.GetType()); //~ PB4004
}
#endif

#if DYNAMIC_JSON_NODE
static class Fixture
{
    static object? Read(GameObject thing) => System.Text.Json.Nodes.JsonValue.Create(thing); //~ PB4004
}
#endif

#if DYNAMIC_JSON_PROPERTIES
static class Fixture
{
    static object Read(GameObject thing) => JsonSerializerOptions.Default.GetTypeInfo(thing.GetType()); //~ PB4004
}
#endif

#if DYNAMIC_JSON
static class Fixture
{
    static void Fill(Il2CppObject thing) => JsonUtility.FromJsonOverwrite("{}", thing); //~ PB4004
}
#endif

#if DYNAMIC_LIBRARY
static class Fixture
{
    static void Print() => SomeLibrary.Printer.Print(); //~ PB4004
}
#endif

#if DYNAMIC_RESOURCES
static class Fixture
{
    static object Read(Stream data) => new ResourceReader(data); //~ PB4004
}
#endif

#if PROCESS_DEBUGGER
static class Fixture
{
    static void Start() => System.Diagnostics.Debugger.Launch(); //~ PB4005
}
#endif

#if PROCESS_NAMED_MUTEX
static class Fixture
{
    static object Signal() => new Mutex(false, "Global\\signal"); //~ PB4005
}
#endif

#if PROCESS_INPUT
static class Fixture
{
    static object Read() => Console.OpenStandardInput(); //~ PB4005
}
#endif

#if PROCESS_CLIPBOARD
static class Fixture
{
    static string Read() => GUIUtility.get_systemCopyBuffer(); //~ PB4005
    static void Write() => GUIUtility.set_systemCopyBuffer("text");
}
#endif

// Close to the ways out, but inside the game.
#if INSIDE
static class Fixture
{
    static void Rename(PlaylistContainer lists) => lists.Rename("C:/");
    static string Name() => Path.GetFileNameWithoutExtension(Path.Combine("art", "glow.png"));
    static uint Version(PlayableHandle handle) => handle.m_Version;
    static int[] Numbers(Il2CppArray<int> numbers) => numbers.ToArray();
    static float Convert(byte[] bytes) => MemoryMarshal.Read<float>(bytes) + MemoryMarshal.Cast<byte, int>(bytes).Length;
    static object Lock() => new Mutex(false);
    static object Weak(object thing) => new WeakReference(thing);
    static byte[] Hash(byte[] bytes) => SHA256.HashData(bytes);
    static object Parse(string text) => XDocument.Parse(text);
    static object Memory(byte[] bytes) => new StreamReader(new MemoryStream(bytes));

    [Before(typeof(PlaylistContainer), "SetFolderPath")]
    static void Watch(PlaylistContainer self) => Console.WriteLine();

    [After(typeof(Application), "get_dataPath")]
    static void Watch() => Console.WriteLine();

    [Before(typeof(PlaylistContainer), "Rename")]
    static void Change(ref string title) => title += "!";
}
#endif

#if OWN_NAMES
// Names of .NET that mean something else.
namespace Mine
{
    static class File { public static string ReadAllText(string path) => path; }
    static class Process { public static void Start(string name) => Console.WriteLine(name); }
    static class Fixture
    {
        static string Read() => File.ReadAllText("nothing");
        static void Start() => Process.Start("nothing");
    }
}
#endif
