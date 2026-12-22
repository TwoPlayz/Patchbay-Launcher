// What a mod owes to other players.
using System;
using System.Runtime.CompilerServices;
using Patchbay;
using RebirthApiClient.Unity;
using RebirthClient.Common.Achievements;
using RebirthClient.Common.Cosmetics;
using RebirthClient.Common.Players.Network;
using RebirthClient.Menu;
using RebirthCommon.Engine;

#if ONLINE
static class Fixture
{
    static void Start(RebirthApiManager manager) => manager.StartStream(); //~ PB4017
    static bool Look(RebirthApiManager manager) => manager.get_IsLoggedIn(); //~ PB4017
}
#endif

#if ACCOUNT
static class Fixture
{
    static bool Ask(SendCodeWindow window) => window.ValidateEmail("a@example.org"); //~ PB4017

    [Before(typeof(SendCodeWindow), "ValidateEmail")]
    static void Watch(string email) => Console.WriteLine(email); //~ PB4017

    [Before(typeof(RebirthClient.Common.ApiClient.Account), "Bind")]
    static void Steal(string authToken) => Console.WriteLine(authToken); //~ PB4017
}
#endif

#if FRIENDS
static class Fixture
{
    static string Look(SocialUser user) => user.get_DisplayName();
    static bool Look(SocialManager social) => social.get_IsHost();
    static bool IsPlaying(RebirthApiClient.Core.Room.EGameRoomState state) => state == RebirthApiClient.Core.Room.EGameRoomState.Playing;
}
#endif

#if STATUS_OF_A_PARTY
static class Fixture
{
    static string? Ask(Patchbay.Interop.Il2CppObject thing) => thing.As<RebirthApiClient.Core.Room.RoomStatus>()?.ToString(); //~ PB4017
}
#endif

#if ID_OF_A_FRIEND
static class Fixture
{
    static object Ask(SocialUser user) => user.get_Id(); //~ PB4017
    static string AskSteam(SocialUser user) => user.get_IdSteam(); //~ PB4017
    static object Ask(SocialManager social) => social._known; //~ PB4017
    static object AskStatus(SocialManager social) => social.GetStatus(); //~ PB4017 PB4017

    [Before(typeof(SocialManager), "Join")]
    static void Watch(Il2CppSystem.Guid account) => Console.WriteLine(account); //~ PB4017

    [Before(typeof(SocialManager), "Greet")]
    static void WatchKey(string joinKey) => Console.WriteLine(joinKey); //~ PB4017
}
#endif

#if ACHIEVEMENT
static class Fixture
{
    static Action Unlock(CheckboxAchievement achievement) => achievement.MarkCompletion; //~ PB4017
}
#endif

#if UNLOCK
static class Fixture
{
    static bool Look(Cosmetic cosmetic) => cosmetic.IsAvailable();

    [After(typeof(Cosmetic), "IsAvailable")]
    static void Watch(bool result) => Console.WriteLine(result);

    [After(typeof(Cosmetic), "IsAvailable")]
    static void Change(ref bool result) => result = true; //~ PB4017
}
#endif

#if CLIENT_CHANGES_PLAY
static class Fixture
{
    static void Reset(Band band) => band.Reset(); //~ PB4021
}
#endif

#if CLIENT_PATCHES_PLAY
static class Fixture
{
    [After(typeof(Band), "GetScore")]
    static void Double(ref int result) => result *= 2; //~ PB4021
}
#endif

#if CLIENT_CHANGES_TIME
static class Fixture
{
    static void Slow() => UnityEngine.Time.set_timeScale(0.5f); //~ PB4021
}
#endif

#if CLIENT_WATCHES
static class Fixture
{
    static int Score(Band band) => band.GetScore();

    [After(typeof(Band), "GetScore")]
    static void Watch(int result) => Console.WriteLine(result);

    [Before(typeof(Band), "AddScore", typeof(int))]
    static void WatchPoints(in int points) => Console.WriteLine(points);

    [After(typeof(Band), "GetScore")]
    static void WatchResult(ref readonly int result) => Console.WriteLine(result);

    [Before(typeof(Band), "Play")]
    static void WatchSolo(Solo solo) => Console.WriteLine(solo.notes);
}
#endif

#if CLIENT_CHANGES_CONTENT
static class Fixture
{
    // `in` only protects the reference, and the runtime stores what is in the object.
    [Before(typeof(Band), "Play")]
    static void Longer(in Solo solo) => solo.notes *= 2; //~ PB4021
}
#endif

#if LOBBY
// side: lobby
static class Fixture
{
    static void Reset(Band band) => band.Reset();
}
#endif

#if LOBBY_WITHOUT_REASON
// side: lobby
// expect: PB4022
static class Fixture
{
    static void Update(MenuManager menu) => menu.Update();
}
#endif

#if EARLY
static class Fixture
{
    [ModuleInitializer]
    internal static void Start() => Next();
    static void Next() => MenuManager.Count(); //~ PB4018
}
#endif

#if EARLY_HARMLESS
static class Fixture
{
    [ModuleInitializer]
    internal static void Start() => Console.WriteLine();
    static void Next() => MenuManager.Count();
}
#endif
