// What the website calls harmful, and what only looks a little like it. None of this would do anything.

#if PASSWORDS
static class Fixture
{
    // harm: passwords or wallets
    static string Where() => @"C:\Browser\User Data\Default\Login Data";
    static string Read() => System.IO.File.ReadAllText("nothing"); //~ PB4001
}
#endif

#if PASSWORDS_OTHER_SLASHES
static class Fixture
{
    // harm: passwords or wallets
    static string Where() => "Chat/Local Storage/leveldb";
    static string Read() => System.IO.File.ReadAllText("nothing"); //~ PB4001
}
#endif

#if ONLY_WORDS
static class Fixture
{
    static string Where() => @"C:\Browser\User Data\Default\Login Data";
}
#endif

#if HALF_OF_THE_WORDS
static class Fixture
{
    static string Title() => "Login Data";
    static string Read() => System.IO.File.ReadAllText("nothing"); //~ PB4001
}
#endif

#if AUTOSTART
static class Fixture
{
    // harm: together with Windows
    static string Key() => @"Software\Microsoft\Windows\CurrentVersion\Run";
    static void Start() => System.Diagnostics.Process.Start("nothing"); //~ PB4005
}
#endif

#if PROTECTION
static class Fixture
{
    // harm: protection of Windows
    static string Command() => "Add-MpPreference -ExclusionPath nothing";
    static void Start() => System.Diagnostics.Process.Start("nothing"); //~ PB4005
}
#endif

#if INJECTION
static class Fixture
{
    // expect: PB4003
    // harm: `CreateRemoteThread`
    [System.Runtime.InteropServices.DllImport("nothing")]
    static extern void CreateRemoteThread();
}
#endif
