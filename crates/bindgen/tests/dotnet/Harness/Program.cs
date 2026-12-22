using System.Collections.Concurrent;
using System.Diagnostics;
using System.Reflection;
using System.Runtime;
using System.Runtime.CompilerServices;
using System.Runtime.InteropServices;
using System.Runtime.Loader;

// Loads generated bindings and lets the runtime judge everything in them: each type, each
// signature, each attribute, and the code of each method, which is compiled but not run.
// Arguments: StageTour.dll, Patchbay.dll.

const BindingFlags All = BindingFlags.Public | BindingFlags.NonPublic | BindingFlags.Static | BindingFlags.Instance | BindingFlags.DeclaredOnly;

var watch = Stopwatch.StartNew();
AssemblyLoadContext.Default.LoadFromAssemblyPath(Path.GetFullPath(args[1]));
var assembly = AssemblyLoadContext.Default.LoadFromAssemblyPath(Path.GetFullPath(args[0]));
var problems = new ConcurrentBag<string>();
int members = 0, methods = 0, attributes = assembly.GetCustomAttributes(false).Length;
long compiledBefore = JitInfo.GetCompiledMethodCount();
var types = assembly.GetTypes();

Parallel.ForEach(types, definition =>
{
    // Generic code is shared between references but compiled anew for each value type.
    Type[][] samples = definition.IsGenericTypeDefinition || definition.GetMethods(All).Any(method => method.IsGenericMethodDefinition)
        ? [[typeof(string)], [typeof(long)]]
        : [[]];
    foreach (var sample in samples)
    {
        try
        {
            var type = definition.IsGenericTypeDefinition ? definition.MakeGenericType(Fill(definition.GetGenericArguments(), sample)) : definition;
            Check(type, sample);
        }
        catch (Exception exception)
        {
            problems.Add($"{definition}: {exception.GetType().Name}: {exception.Message}");
        }
    }
});

foreach (string problem in problems.Order().Take(50)) Console.WriteLine(problem);
Console.WriteLine($"{types.Length} types, {members} members, {attributes} attributes, {methods} methods, {JitInfo.GetCompiledMethodCount() - compiledBefore} compiled, {problems.Count} problems in {watch.ElapsedMilliseconds} ms");
return problems.IsEmpty ? 0 : 1;

void Check(Type type, Type[] sample)
{
    RuntimeHelpers.RunClassConstructor(type.TypeHandle);
    Interlocked.Add(ref attributes, type.GetCustomAttributes(false).Length);
    if (type.StructLayoutAttribute is { Value: LayoutKind.Explicit } layout && !type.IsGenericType)
    {
        int size = RuntimeHelpers.SizeOf(type.TypeHandle);
        if (size != layout.Size) problems.Add($"{type} has {size} bytes instead of {layout.Size}");
    }
    foreach (var member in type.GetMembers(All))
    {
        Interlocked.Increment(ref members);
        try
        {
            Interlocked.Add(ref attributes, member.GetCustomAttributes(false).Length);
            switch (member)
            {
                case FieldInfo field:
                    _ = field.FieldType.FullName;
                    if (field.IsLiteral) _ = field.GetRawConstantValue();
                    break;
                case PropertyInfo property:
                    _ = (property.PropertyType, property.GetIndexParameters().Length, property.GetAccessors(true).Length);
                    break;
                case EventInfo definedEvent:
                    _ = (definedEvent.EventHandlerType, definedEvent.AddMethod, definedEvent.RemoveMethod);
                    break;
                case MethodBase method:
                    _ = method.ToString();
                    foreach (var parameter in method.GetParameters())
                    {
                        _ = (parameter.Name, parameter.ParameterType.FullName);
                        Interlocked.Add(ref attributes, parameter.GetCustomAttributes(false).Length);
                    }
                    Type[] arguments = [.. type.GetGenericArguments(), .. method.IsGenericMethodDefinition ? Fill(method.GetGenericArguments(), sample) : []];
                    RuntimeHelpers.PrepareMethod(method.MethodHandle, [.. arguments.Select(argument => argument.TypeHandle)]);
                    Interlocked.Increment(ref methods);
                    break;
            }
        }
        catch (Exception exception)
        {
            problems.Add($"{type}: {member}: {exception.GetType().Name}: {exception.Message}");
        }
    }
}

static Type[] Fill(Type[] parameters, Type[] sample) => [.. parameters.Select(_ => sample[0])];
