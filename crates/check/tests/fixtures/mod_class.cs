// own entry
using Patchbay;

public abstract class Base : Mod
{
    protected override void OnLoad() => Log.Info("base");
}

#if FINE
public sealed class Derived : Base;
#endif

#if NONE
// expect: PB4013
#endif

#if OWN_BASE
// expect: PB4013
namespace Fake
{
    // The name is not enough.
    public class Mod;
    public sealed class Derived : Mod;
}
#endif

#if SEVERAL
public sealed class First : Base { public First() => Log.Info("first"); } //~ PB4014
public sealed class Second : Base { public Second() => Log.Info("second"); }
#endif

#if CONSTRUCTOR
public sealed class Derived : Base { public Derived(int number) => Log.Info("no"); } //~ PB4015
#endif

#if INTERNAL
sealed class Derived : Base { public Derived() => Log.Info("no"); } //~ PB4015
#endif

#if NESTED
static class Hidden
{
    public sealed class Derived : Base { public Derived() => Log.Info("no"); } //~ PB4015
}
#endif
