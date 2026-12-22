using Patchbay.Internal;

namespace Patchbay;

/// <summary>What the game does after a <see cref="BeforeAttribute">Before</see> patch.</summary>
public enum Flow
{
    /// <summary>Goes on as usual.</summary>
    Continue,

    /// <summary>
    /// Leaves out the game's method and all replacements. The patch has to provide the result
    /// through <c>ref result</c> if the method returns one.
    /// </summary>
    Skip,
}

/// <summary>
/// Order of patches on the same method. Higher ones run first; of several replacements the highest
/// one is called by the game and reaches the others through <c>original</c>. Equal ones run in load order.
/// </summary>
public enum Priority
{
    /// <summary>After everybody else.</summary>
    Last = -100,

    /// <summary>Later than normal.</summary>
    Low = -50,

    /// <summary>The default.</summary>
    Normal = 0,

    /// <summary>Earlier than normal.</summary>
    High = 50,

    /// <summary>Before everybody else.</summary>
    First = 100,
}

/// <summary>
/// Base of <see cref="BeforeAttribute"/>, <see cref="AfterAttribute"/> and <see cref="ReplaceAttribute"/>.
/// </summary>
/// <remarks>
/// Patch methods are static. Their parameters are matched by name: <c>self</c> is the object the
/// method was called on, <c>result</c> the return value, <c>original</c> the replaced method, and
/// every other name is a parameter of the game's method. Leave out what you do not need. Use
/// <c>ref</c> to change a value.
/// </remarks>
[AttributeUsage(AttributeTargets.Method, AllowMultiple = true)]
public abstract class PatchAttribute : Attribute
{
    private protected PatchAttribute(Type type, string method, Type[]? parameters)
    {
        Type = type;
        Method = method;
        Parameters = parameters;
    }

    /// <summary>The type that declares the method.</summary>
    public Type Type { get; }

    /// <summary>Name of the method: <c>".ctor"</c> for a constructor, <c>"get_X"</c> and <c>"set_X"</c> for a property.</summary>
    public string Method { get; }

    /// <summary>Parameter types that pick an overload, or null if there is only one method of that name.</summary>
    public Type[]? Parameters { get; }

    /// <summary>Order among the patches of all mods on this method.</summary>
    public Priority Priority { get; set; }
}

/// <summary>
/// Runs the marked method before a method of the game. It returns nothing, or a <see cref="Flow"/>
/// to leave out the game's method.
/// </summary>
public sealed class BeforeAttribute : PatchAttribute
{
    /// <summary>Patches the only method with this name.</summary>
    /// <param name="type">The type that declares the method.</param>
    /// <param name="method">Name of the method.</param>
    public BeforeAttribute(Type type, string method) : base(type, method, null) { }

    /// <summary>Patches one of several methods with this name.</summary>
    /// <param name="type">The type that declares the method.</param>
    /// <param name="method">Name of the method.</param>
    /// <param name="parameters">Its parameter types. Write <c>ref int</c> as <c>typeof(int)</c>.</param>
    public BeforeAttribute(Type type, string method, params Type[] parameters) : base(type, method, parameters) { }
}

/// <summary>
/// Runs the marked method after a method of the game, also if a patch skipped or replaced it, but
/// not if it threw an exception. It returns nothing.
/// </summary>
public sealed class AfterAttribute : PatchAttribute
{
    /// <inheritdoc cref="BeforeAttribute(System.Type, string)"/>
    public AfterAttribute(Type type, string method) : base(type, method, null) { }

    /// <inheritdoc cref="BeforeAttribute(System.Type, string, System.Type[])"/>
    public AfterAttribute(Type type, string method, params Type[] parameters) : base(type, method, parameters) { }
}

/// <summary>
/// Runs the marked method instead of a method of the game. It returns what that method returns and
/// can take an <see cref="Original"/> or <see cref="Original{T}"/> to run it after all.
/// </summary>
public sealed class ReplaceAttribute : PatchAttribute
{
    /// <inheritdoc cref="BeforeAttribute(System.Type, string)"/>
    public ReplaceAttribute(Type type, string method) : base(type, method, null) { }

    /// <inheritdoc cref="BeforeAttribute(System.Type, string, System.Type[])"/>
    public ReplaceAttribute(Type type, string method, params Type[] parameters) : base(type, method, parameters) { }
}

/// <summary>The method behind a <see cref="ReplaceAttribute">Replace</see> patch: another mod's replacement or the game's own.</summary>
public readonly ref struct Original
{
    readonly ref CallState state;
    readonly int level;

    internal Original(ref CallState state, int level)
    {
        this.state = ref state;
        this.level = level;
    }

    /// <summary>
    /// Runs it with the arguments of this call, including changes made through <c>ref</c> parameters.
    /// </summary>
    /// <exception cref="Interop.Il2CppException">The game threw. Let it pass and the game's caller gets it as usual.</exception>
    public void Invoke() => CallChain.CallOriginal(ref state, level);
}

/// <summary>The method behind a <see cref="ReplaceAttribute">Replace</see> patch: another mod's replacement or the game's own.</summary>
/// <typeparam name="T">What the method returns.</typeparam>
public readonly unsafe ref struct Original<T>
{
    readonly ref CallState state;
    readonly int level;

    internal Original(ref CallState state, int level)
    {
        this.state = ref state;
        this.level = level;
    }

    /// <summary>
    /// Runs it with the arguments of this call, including changes made through <c>ref</c> parameters.
    /// </summary>
    /// <returns>What it returned.</returns>
    /// <exception cref="Interop.Il2CppException">The game threw. Let it pass and the game's caller gets it as usual.</exception>
    public T Invoke()
    {
        CallChain.CallOriginal(ref state, level);
        return Marshaller<T>.Read(state.Result);
    }
}
