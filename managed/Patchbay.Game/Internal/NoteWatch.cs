using RebirthClient.Common;
using RebirthClient.Gameplay.Controllers;
using RebirthCommon.Engine;
using RebirthCommon.Engine.Drums;
using RebirthCommon.Engine.GamePad;
using RebirthCommon.Engine.Guitar;
using RebirthCommon.Info;

namespace Patchbay.Internal;

/// <summary>
/// Listens to the game's own events, of which every player has a set. Their code is generic, so it
/// could not be patched, and this way nothing is done for players nobody asks about.
/// </summary>
internal static class NoteWatch
{
    public static readonly GameGroup Group = new("Game.Notes", static () => [typeof(NoteWatch)], static () => Frame(), SongWatch.Group,
        static () => [
            (JudgementResult.Miss, nameof(Judgement.Miss)), (JudgementResult.Okay, nameof(Judgement.Okay)), (JudgementResult.Good, nameof(Judgement.Good)),
            (JudgementResult.Great, nameof(Judgement.Great)), (JudgementResult.Perfect, nameof(Judgement.Perfect)), (JudgementResult.Max, nameof(Judgement.Max)),
            (Difficulty.Beginner, nameof(PartDifficulty.Beginner)), (Difficulty.Easy, nameof(PartDifficulty.Easy)), (Difficulty.Medium, nameof(PartDifficulty.Medium)),
            (Difficulty.Hard, nameof(PartDifficulty.Hard)), (Difficulty.Expert, nameof(PartDifficulty.Expert)), (Difficulty.ExpertPlus, nameof(PartDifficulty.ExpertPlus)),
            (Instrument.FiveFretGuitar, nameof(Instrument.FiveFretGuitar)), (Instrument.FiveFretRhythm, nameof(Instrument.FiveFretRhythm)),
            (Instrument.FourLaneDrums, nameof(Instrument.FourLaneDrums)), (Instrument.ProDrums, nameof(Instrument.ProDrums)),
            (Instrument.FourLanePad, nameof(Instrument.FourLanePad)), (Instrument.FiveLanePad, nameof(Instrument.FiveLanePad)),
            (Instrument.Vocals, nameof(Instrument.Vocals)), (Instrument.Harmony, nameof(Instrument.Harmony)),
        ]);
    public static readonly HandlerList<Action<NoteHit>> Hit = new("Game.Notes.Hit");
    public static readonly HandlerList<Action<NoteMiss>> Missed = new("Game.Notes.Missed");
    public static readonly HandlerList<Action<StreakBreak>> StreakBroken = new("Game.Notes.StreakBroken");

    /// <summary>
    /// What the game's events hold on to. It lets go of the player after the song: the player leads to
    /// the game's objects and these to the events, and neither garbage collector sees the whole ring.
    /// </summary>
    sealed class Listener(NotePlayer player)
    {
        public NotePlayer? Player = player;
    }

    static readonly HashSet<nint> Known = [];
    static readonly List<Listener> Listeners = [];
    static int round, count;

    static void Frame()
    {
        var manager = Stage.Playing;
        if (manager is null || round != Stage.Round)
        {
            foreach (var listener in Listeners) listener.Player = null;
            Listeners.Clear();
            Known.Clear();
            count = 0;
            round = Stage.Round;
        }
        if (manager is null || !Hit.IsUsed && !Missed.IsUsed && !StreakBroken.IsUsed) return;
        // Somebody may join or leave in the middle of a song.
        var controllers = manager._controllers;
        if (controllers.Count == count) return;
        count = controllers.Count;
        for (int i = 0; i < count; i++)
            if (Known.Add(controllers[i].Pointer)) Listen(controllers[i]);
    }

    static void Listen(PlayerController controller)
    {
        var config = controller.EngineControl.GetConfig();
        if (config.IsBot || config.IsRemotePlayer || config.IsReplay) return;
        var part = controller.Part;
        var player = new Listener(new NotePlayer(
            GlobalVariables.Players.TryGetPlayerIndex(controller.Player), Part(part.Instrument), (PartDifficulty)(int)part.Difficulty, controller));
        Listeners.Add(player);
        if (controller.As<FiveFretController>() is { } guitar)
        {
            var events = guitar._engine.Events;
            events.OnNoteHit += (in GuitarNoteGroup note, int lanes, JudgementResult judgement, int index) => RaiseHit(player, judgement, lanes, index);
            events.OnNoteMiss += (in GuitarNoteGroup note, int index) => RaiseMiss(player, index);
            events.OnStreakBreak += (length, _, _, _) => RaiseBreak(player, length);
        }
        else if (controller.As<FourLaneDrumsController>() is { } drums)
        {
            var events = drums._engine.Events;
            events.OnNoteHit += (in DrumNoteGroup note, int lanes, JudgementResult judgement, int index) => RaiseHit(player, judgement, lanes, index);
            events.OnNoteMiss += (in DrumNoteGroup note, int index) => RaiseMiss(player, index);
            events.OnStreakBreak += (length, _, _, _) => RaiseBreak(player, length);
        }
        else if (controller.As<PadController>() is { } pad)
        {
            var events = pad._engine.Events;
            events.OnNoteHit += (in PadNoteGroup note, int lanes, JudgementResult judgement, int index) => RaiseHit(player, judgement, lanes, index);
            events.OnNoteMiss += (in PadNoteGroup note, int index) => RaiseMiss(player, index);
            events.OnStreakBreak += (length, _, _, _) => RaiseBreak(player, length);
        }
        else if (controller.As<VocalsController>() is { } vocals)
        {
            var events = vocals._engine.Events;
            events.OnPhraseHitEvent += (phrase, judgement) => RaiseHit(player, judgement, 0, -1);
            events.OnPhraseMissEvent += phrase => RaiseMiss(player, -1);
            events.OnStreakBreak += (length, _, _, _) => RaiseBreak(player, length);
        }
    }

    static void RaiseHit(Listener listener, JudgementResult judgement, int lanes, int index)
    {
        if (listener.Player is { } player) Hit.Raise(new NoteHit(player, (Judgement)(int)judgement, lanes, index), static (handler, note) => handler(note));
    }

    static void RaiseMiss(Listener listener, int index)
    {
        if (listener.Player is { } player) Missed.Raise(new NoteMiss(player, index), static (handler, note) => handler(note));
    }

    static void RaiseBreak(Listener listener, int length)
    {
        if (length > 0 && listener.Player is { } player) StreakBroken.Raise(new StreakBreak(player, length), static (handler, streak) => handler(streak));
    }

    static PlayerPart Part(Instrument instrument) => instrument switch
    {
        Instrument.FiveFretGuitar => PlayerPart.Guitar,
        Instrument.FiveFretRhythm => PlayerPart.Rhythm,
        Instrument.FourLaneDrums => PlayerPart.Drums,
        Instrument.ProDrums => PlayerPart.ProDrums,
        Instrument.FourLanePad => PlayerPart.Pad4,
        Instrument.FiveLanePad => PlayerPart.Pad5,
        Instrument.Vocals => PlayerPart.Vocals,
        Instrument.Harmony => PlayerPart.Harmony,
        _ => PlayerPart.Other,
    };
}
