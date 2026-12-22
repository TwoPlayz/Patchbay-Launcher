using Il2CppSystem.Collections.Generic;
using Patchbay;
using Patchbay.Interop;
using RebirthClient.Common;
using RebirthClient.Common.Song;
using RebirthClient.Gameplay;
using RebirthClient.Gameplay.Controllers;
using RebirthCommon.Engine;
using RebirthCommon.Engine.Events;
using RebirthCommon.Engine.Guitar;
using TMPro;
using UnityEngine;
using UnityEngine.SceneManagement;
using UnityEngine.UI;

namespace ExampleMod;

/// <summary>Code as mod authors write it. It is only compiled: nothing here can run without the game.</summary>
public sealed class Example : Mod
{
    TMP_Text? label;

    protected override void OnLoad()
    {
        SceneManager.sceneLoaded += (scene, mode) => Log.Info($"{scene.name}, {mode}");
        Events.Update += Update;
    }

    void Update(float delta)
    {
        // Unity's own operators decide whether an object still exists.
        if (label == null) label = FindLabel();
        if (!label) return;
        label!.text = $"Score {CurrentScore()}";
        label.color = Color.Lerp(Color.white, new Color(1f, 0.5f, 0f), Mathf.PingPong(Time.time, 1f));
        label.transform.position += Vector3.up * delta;
    }

    static TMP_Text? FindLabel()
    {
        var parent = GameObject.Find("Canvas");
        if (parent == null) return null;
        var created = new GameObject("Example label");
        created.transform.SetParent(parent.transform, false);
        return created.AddComponent<TextMeshProUGUI>();
    }

    static int CurrentScore()
    {
        var manager = UnityEngine.Object.FindFirstObjectByType<GameplayManager>();
        return manager == null || manager.Paused ? 0 : manager.BandScore;
    }

    internal static string Songs()
    {
        SongManager songs = GlobalVariables.Songs;
        // A private field of the game, with the generic types of the game.
        Dictionary_2<string, SongNode> nodes = songs._songNodes;
        return nodes.TryGetValue("some_song", out SongNode node) ? node.ToString() : $"none of {nodes.Count}";
    }

    internal static float Lists(GameplayManager manager)
    {
        List_1<PlayerController> controllers = manager._controllers;
        var numbers = new List_1<int>();
        numbers.Add(3);
        numbers[0] += 4;
        int sum = 0;
        foreach (int number in numbers) sum += number;
        for (int i = 0; i < controllers.Count; i++) controllers[i].gameObject.SetActive(true);
        Il2CppArray<Vector3> points = new[] { Vector3.zero, new Vector3 { x = 1, z = 2 } };
        return sum + points[1].magnitude + points.Length;
    }

    internal void Delegates(Button button, GameplayManager manager, GuitarEngineEvents events)
    {
        // Events take lambdas. A method needs a delegate, because C# does not convert a lambda twice.
        Action looped = () => Log.Info("again");
        manager.SongLooped += looped;
        manager.SongLooped -= looped;
        events.OnNoteHit += (in GuitarNoteGroup note, int lanes, JudgementResult judgement, int index) => Log.Info($"{index}: {judgement}");
        button.onClick.AddListener(looped);
        button.onClick.RemoveListener(looped);
        button.onClick.AddListener((Action)(() => Log.Info("clicked")));
        Il2CppSystem.Func_2<int, string> text = (Func<int, string>)(static number => $"{number}");
        Log.Info(text.Invoke(5));
    }

    internal static Vector3 Structs(Vector3 from, Transform target)
    {
        Vector3 velocity = default, to = target.position;
        var smooth = Vector3.SmoothDamp(from, to, ref velocity, 0.3f, float.PositiveInfinity, Time.deltaTime);
        var cross = Vector3.Cross(in from, new Vector3(0, 1, 0));
        smooth.Normalize();
        smooth.y = Mathf.Clamp(cross.y, 0f, Mathf.Epsilon);
        Quaternion turned = Quaternion.Euler(0, 90, 0) * target.rotation;
        // The struct with references: C# has a class for it.
        return Physics.Raycast(from, turned * Vector3.forward, out RaycastHit hit) && from != smooth ? hit.point : smooth;
    }

    internal static string Enums(KeyCode key) => key switch
    {
        KeyCode.Escape => "back",
        >= KeyCode.Alpha0 and <= KeyCode.Alpha9 => $"{key - KeyCode.Alpha0}",
        _ => key.ToString(),
    };

    internal static bool Interfaces(GameplayManager manager)
    {
        var players = manager.Players;
        int count = players.Cast<IReadOnlyCollection_1<PlayerController>>().Count;
        return count > 0 && players[0].Is<MonoBehaviour>() && Il2CppObject.Box(count)!.Unbox<int>() == count;
    }
}

static class Patches
{
    [Before(typeof(GameplayManager), nameof(GameplayManager.FinishSong))]
    static Flow BeforeFinish(GameplayManager self) => self.Paused ? Flow.Skip : Flow.Continue;

    [After(typeof(GameplayManager), "get_BandScore")]
    static void AfterScore(ref int result) => result++;

    [Before(typeof(SongManager), nameof(SongManager.GetSongNode))]
    static void BeforeNode(ref string id) => id = id.Trim();

    [After(typeof(Band), ".ctor")]
    static void NewBand(Band self) => Log.Info($"{self.Mode}");

    // The asynchronous part of a method is in a type the compiler made.
    [After(typeof(GameplayManager._Start_d__192), nameof(GameplayManager._Start_d__192.MoveNext))]
    static void AfterStart() { }
}
