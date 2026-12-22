using System.Diagnostics;
using System.Reflection;
using System.Runtime.CompilerServices;
using System.Runtime.Loader;

/// Lets the runtime itself judge an emitted assembly.
static class Load
{
    const BindingFlags All = BindingFlags.Public | BindingFlags.NonPublic | BindingFlags.Static
        | BindingFlags.Instance | BindingFlags.DeclaredOnly;

    public static int File(string path)
    {
        var watch = Stopwatch.StartNew();
        var context = new AssemblyLoadContext(path);
        context.Resolving += (_, name) =>
            context.LoadFromAssemblyPath(Path.Combine(Path.GetDirectoryName(path)!, name.Name + ".dll"));
        var assembly = context.LoadFromAssemblyPath(path);
        _ = assembly.GetCustomAttributes(false);
        int types = 0, members = 0, compiled = 0, attributes = 0;
        foreach (var definition in assembly.GetTypes())
        {
            types++;
            var type = definition.IsGenericTypeDefinition
                ? definition.MakeGenericType(Arguments(definition.GetGenericArguments()))
                : definition;
            RuntimeHelpers.RunClassConstructor(type.TypeHandle);
            _ = type.GetInterfaces();
            attributes += definition.GetCustomAttributes(false).Length;
            if (type.StructLayoutAttribute is { Value: System.Runtime.InteropServices.LayoutKind.Explicit })
                RuntimeHelpers.GetUninitializedObject(type);
            foreach (var member in type.GetMembers(All))
            {
                members++;
                attributes += member.GetCustomAttributes(false).Length;
                switch (member)
                {
                    case FieldInfo field:
                        _ = field.FieldType.FullName;
                        if (field.IsLiteral)
                            _ = field.GetRawConstantValue();
                        break;
                    case PropertyInfo property:
                        _ = (property.PropertyType, property.GetIndexParameters().Length, property.GetAccessors().Length);
                        break;
                    case EventInfo definedEvent:
                        _ = (definedEvent.EventHandlerType, definedEvent.AddMethod, definedEvent.RemoveMethod);
                        break;
                    case MethodBase method:
                        _ = method.ToString();
                        foreach (var parameter in method.GetParameters())
                            _ = (parameter.Name, parameter.ParameterType, parameter.HasDefaultValue ? parameter.RawDefaultValue : null);
                        if (method.IsAbstract)
                            break;
                        _ = method.GetMethodBody()!.LocalVariables.Count;
                        Prepare(type, method);
                        compiled++;
                        break;
                }
            }
        }
        Console.WriteLine($"{Path.GetFileName(path)}: {types} types, {members} members, {attributes} attributes, "
            + $"{compiled} methods compiled in {watch.ElapsedMilliseconds} ms");
        return 0;
    }

    static void Prepare(Type type, MethodBase method)
    {
        var arguments = type.GetGenericArguments();
        if (method.IsGenericMethodDefinition)
            arguments = [.. arguments, .. Arguments(method.GetGenericArguments())];
        if (arguments.Length == 0)
            RuntimeHelpers.PrepareMethod(method.MethodHandle);
        else
            RuntimeHelpers.PrepareMethod(method.MethodHandle, [.. arguments.Select(argument => argument.TypeHandle)]);
    }

    static Type[] Arguments(Type[] parameters) => [.. parameters.Select(_ => typeof(string))];
}
