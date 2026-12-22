using System.Runtime.CompilerServices;
using System.Runtime.InteropServices;
using Patchbay.Internal;

namespace Patchbay.Runtime;

/// <summary>Where the loader hands over.</summary>
internal static unsafe class Entry
{
    const int WrongLoader = 1, Failed = 2;

    static readonly ModLog Log = new("runtime");

    static Entry()
    {
        AppDomain.CurrentDomain.UnhandledException += static (_, failure) =>
            Log.Error("A background thread of a mod failed, which ends the game", failure.ExceptionObject as Exception);
        TaskScheduler.UnobservedTaskException += static (_, failure) => Log.Error("Nobody handled the failure of a task", failure.Exception);
    }

    /// <summary>Called once by the loader, on Unity's main thread. Zero means success.</summary>
    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    internal static uint Start(HostApi* host, Text planText)
    {
        if (host->Abi != HostApi.Version || host->Size < sizeof(HostApi)) return WrongLoader;
        Session? session = null;
        try
        {
            Host.Use(host);
            ModLog.Write = Host.Log;
            var plan = Plan.Parse(planText.ToString());
            session = new Session(plan.Mode.Session, plan.Instance, plan.Mode.Mods, TimeProvider.System);
            session.SetState("starting");
            ModLog.Write = (level, source, text) =>
            {
                Host.Log(level, source, text);
                if (level == ModLog.Level.Error) session.AddError(source, text);
            };

            Il2Cpp.Start(Host.Export, host->Call);
            GameThread.ClaimMain();
            SynchronizationContext.SetSynchronizationContext(new MainThreadContext());
            new Runner(plan.Mode, plan.Instance, session).Start();
            Log.Info($"ready, .NET {Environment.Version}, waiting for the first frame");
            return 0;
        }
        catch (Exception exception)
        {
            Log.Error("The mod runtime could not start", exception);
            session?.SetState("failed");
            return Failed;
        }
    }
}
