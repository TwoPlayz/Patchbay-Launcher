using System.Reflection;
using Patchbay.Internal;
using Patchbay.Interop;

namespace Patchbay.Runtime;

/// <summary>A patch that is ready to be put on its method.</summary>
internal sealed record BoundPatch(GameMethod Method, Patch Patch);

/// <summary>Finds the patch methods of a mod and the methods of the game they belong to.</summary>
internal static class PatchBinder
{
    const BindingFlags Declared =
        BindingFlags.Static | BindingFlags.Instance | BindingFlags.Public | BindingFlags.NonPublic | BindingFlags.DeclaredOnly;

    /// <summary>
    /// Prepares all patches without changing the game. Everything that is wrong ends up in
    /// <paramref name="problems"/>, so that an author sees all mistakes at once.
    /// </summary>
    public static List<BoundPatch> Bind(IEnumerable<Type> types, ModLog owner, List<string> problems)
    {
        var bound = new List<BoundPatch>();
        foreach (var method in types.SelectMany(type => type.GetMethods(Declared)))
        {
            try
            {
                if (!method.IsDefined(typeof(PatchAttribute))) continue;
                foreach (var attribute in method.GetCustomAttributes<PatchAttribute>()) bound.Add(Bind(method, attribute, owner));
            }
            catch (Exception exception)
            {
                problems.Add($"The patch {method.DeclaringType?.Name}.{method.Name} cannot be used: {exception.Message.TrimEnd('.')}.");
            }
        }
        return bound;
    }

    /// <summary>The same for Patchbay.Game: returns what puts the patches on the game.</summary>
    public static Action Prepare(IEnumerable<Type> types, ModLog owner, List<string> problems)
    {
        var patches = Bind(types, owner, problems);
        return () =>
        {
            foreach (var (method, patch) in patches) PatchChain.Add(method, patch);
        };
    }

    static BoundPatch Bind(MethodInfo patch, PatchAttribute attribute, ModLog owner)
    {
        if (!patch.IsStatic) throw new PatchException("it has to be static");
        if (patch.ContainsGenericParameters) throw new PatchException("it is generic, so nobody could say with which types to call it");
        var kind = attribute switch
        {
            BeforeAttribute => PatchKind.Before,
            AfterAttribute => PatchKind.After,
            _ => PatchKind.Replace,
        };

        var target = FindTarget(attribute);
        if (target.IsGenericMethodDefinition)
            throw new PatchException($"{Describe(target)} is generic, and the game shares the code of generic methods between types");
        var game = SignatureMatch.Find(GameClass.Of(attribute.Type), target)
            ?? throw new PatchException($"{Describe(target)} cannot be told apart from other methods in this version of the game");
        if (PatchChain.Problem(game) is { } problem) throw new PatchException($"{Describe(target)} cannot be patched, because {problem}");

        string name = $"{patch.DeclaringType?.Name}.{patch.Name} on {attribute.Type.Name}.{target.Name}";
        return new BoundPatch(game, new Patch(kind, name, owner, attribute.Priority, PatchCompiler.Compile(patch, kind, target, game)));
    }

    /// <summary>The method in <c>StageTour.dll</c> that an attribute means.</summary>
    static MethodBase FindTarget(PatchAttribute attribute)
    {
        var (type, name) = (attribute.Type, attribute.Method);
        if (type.ContainsGenericParameters || type.IsGenericType)
            throw new PatchException($"{PatchCompiler.Name(type)} is generic, and the game shares the code of generic types between them");
        var named = Named(type, name);
        if (named.Length == 0) throw new PatchException(Missing(type, name));

        var found = attribute.Parameters is { } wanted
            ? Array.FindAll(named, method => method.GetParameters().Select(static parameter => Plain(parameter.ParameterType)).SequenceEqual(wanted))
            : named;
        string overloads = string.Join(", ", named.Select(Describe));
        return found switch
        {
            [var only] => only,
            [] => throw new PatchException($"no {type.Name}.{name} has these parameters; there is {overloads}"),
            _ => throw new PatchException($"there are several {type.Name}.{name}, so add the parameter types to the attribute; there is {overloads}"),
        };
    }

    static MethodBase[] Named(Type type, string name) =>
        [.. type.GetMembers(Declared).OfType<MethodBase>().Where(method =>
            (method.Name == name || method.GetCustomAttribute<OriginalNameAttribute>()?.Name == name) && !IsWrapper(method))];

    /// <summary>The constructor every generated class has for existing objects is not part of the game.</summary>
    static bool IsWrapper(MethodBase method) => method.IsConstructor && method.GetParameters() is [{ ParameterType: var type }] && type == typeof(ObjectPointer);

    static string Missing(Type type, string name)
    {
        if (type.GetProperty(name, Declared) is not null)
            return $"{type.Name}.{name} is a property; patch \"get_{name}\" or \"set_{name}\"";
        for (var parent = type.BaseType; parent is not null && parent != typeof(Il2CppObject); parent = parent.BaseType)
            if (Named(parent, name).Length > 0) return $"{name} is declared by {parent.Name}, so use typeof({parent.Name})";
        return $"{type.Name} has no method \"{name}\"";
    }

    static Type Plain(Type type) => type.IsByRef ? type.GetElementType()! : type;

    static string Describe(MethodBase method) =>
        $"{method.DeclaringType!.Name}.{method.Name}({string.Join(", ", method.GetParameters().Select(parameter => $"{PatchCompiler.Name(parameter.ParameterType)} {parameter.Name}"))})";
}
