// Embedded.dll, Separate.dll and Separate.pdb are this project, built twice:
//   dotnet build -c Release --artifacts-path <temp> -p:AssemblyName=Embedded -p:DebugType=embedded
//   dotnet build -c Release --artifacts-path <temp> -p:AssemblyName=Separate -p:DebugType=portable
// tests/reader.rs knows line numbers of this file, so build both again after changing it.
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Threading.Tasks;

[assembly: Fixture.Everything(-1, "text", typeof(Dictionary<string, int[]>.Enumerator), Fixture.Level.High,
    new[] { 'a', '\u20ac' }, 2.5f, Named = new object[] { 1L, null, typeof(int), Fixture.Level.Low, "x" }, Field = true)]

namespace Fixture
{
    public enum Level : ushort { Low, High = 60000 }

    public sealed class EverythingAttribute(int number, string text, Type type, Level level, char[] chars, object boxed) : Attribute
    {
        public object[] Named { get; set; }
        public bool Field;
        public object All => (number, text, type, level, chars, boxed);
    }

    public class Generic<T> : Attribute where T : struct
    {
        public delegate T Maker(in T from);
        public T[,] Grid = new T[2, 2];
        public class Inner<U> { public (T, U) Pair; }
    }

    [Generic<int>]
    public static class Code
    {
        const string Literal = "caf\u00e9";

        [DllImport("kernel32.dll", EntryPoint = "GetTickCount")]
        static extern uint Ticks();

        public static int Simple(int value)
        {
            if (value > 3)
                return value * 2;
            Console.WriteLine(Literal);
            return Ticks() > 0 ? 1 : 0;
        }

        public static string Handlers(string text)
        {
            try
            {
                return int.Parse(text).ToString();
            }
            catch (FormatException error) when (error.Message.Length > 1)
            {
                return "format";
            }
            catch (OverflowException)
            {
                return "overflow";
            }
            finally
            {
                Console.WriteLine("done");
            }
        }

        public static int Switch(int value) => value switch
        {
            0 => 10, 1 => 20, 2 => 5, 3 => 40, 4 => 1, _ => -1,
        };

        public static unsafe int Pointers(int[] data, delegate* unmanaged[Cdecl]<int, int> call)
        {
            var buffer = stackalloc int[4];
            fixed (int* start = data)
                buffer[0] = *start;
            return call == null ? buffer[0] : call(buffer[0]);
        }

        public static IEnumerable<int> Iterator()
        {
            foreach (var item in new List<int> { 1 })
                yield return item;
        }

        public static async Task<int> Later()
        {
            await Task.Yield();
            return 1;
        }

#line 1000 "Generated.cs"
        public static void Elsewhere() { Console.WriteLine();
#line hidden
            Console.WriteLine();
#line default
        }

        public static T Pick<T>(T first, T second) where T : IComparable<T>
            => first.CompareTo(second) > 0 ? first : Pick<T>(second, second);
    }
}
