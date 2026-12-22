//! What Patchbay keeps out of reach in the game for the sake of other players, and what changes the
//! notes everybody plays. Ways out of the game are in `closed.rs`.
//!
//! All names are those of the game, not of the bindings. `tests/game.rs` makes sure that they exist in
//! the real game, so that a rule does not silently stop working after an update.

use crate::closed::{is_named, words};

/// What talks to the servers of the game, with the player's login. Nothing in here is for mods, not even
/// to look at: they can send what they see to their own sites.
pub const SERVICE_NAMESPACES: &[&str] = &["RebirthApiClient", "RebirthClient.Common.ApiClient"];
/// Friends and parties. Reading is fine unless it is a secret. What a mod could send there would leave
/// the computer.
pub const ONLINE_NAMESPACES: &[&str] = &["RebirthClient.Common.Players.Network"];
/// Words for what only the player and the game may know, without an `s` at the end: ways to log in, to
/// join a party, and who somebody is outside of the game. A patch does not get to see them either.
const SECRETS: &[&str] = &[
    "account id",
    "auth ticket",
    "auth token",
    "credential",
    "email",
    "friend code",
    "game server",
    "id epic",
    "id nintendo",
    "id playstation",
    "id steam",
    "id token",
    "id xbox",
    "join key",
    "online id",
    "password",
    "platform id",
    "room id",
    "room key",
    "session id",
    "user id",
];
const USER: &str = "RebirthClient.Common.Players.Network.SocialUser";
/// The service tells this one who wrote, invited or left.
pub const SERVICE_EVENTS: &str = "RebirthClient.Common.ServerEventHandler";
/// Where a player types such things. Nothing in here is for mods, not even to look at.
pub const ACCOUNT_TYPES: &[&str] = &[
    "RebirthClient.Menu.AccountSettingsMenu.AccountSettingsMenu",
    "RebirthClient.Menu.ForgotPasswordScreen",
    "RebirthClient.Menu.SendCodeWindow",
    "RebirthClient.Menu.VerifyCodeWindow",
    "RebirthClient.NewPasswordWindow",
];

/// Neither to be called nor to be changed by a patch. `*` as the type is any type of `RebirthClient`.
pub const OUT_OF_REACH: &[(&str, &str, &str)] = &[
    ("*", "UnlockAchievement", "achievements"),
    ("*", "UpdateAchievementProgress", "achievements"),
    (
        "RebirthClient.Common.Achievements.CheckboxAchievement",
        "MarkCompletion",
        "achievements",
    ),
    (
        "RebirthClient.Common.Achievements.CountedAchievement",
        "set_Progression",
        "achievements",
    ),
    (
        "RebirthClient.Common.Achievements.SongTrackingAchievement",
        "AddSong",
        "achievements",
    ),
    ("*", "DoEntitlementCheckForOnlinePlay", "purchases"),
    ("*", "TryToResolveEntitlementsForOnlinePlay", "purchases"),
    ("*", "QuickJoinRoom", "matchmaking with strangers"),
    ("*", "StartMatchmaking", "matchmaking with strangers"),
    ("*", "StartMatchmakingAsync", "matchmaking with strangers"),
    ("*", "ResumeMatchmakingAsync", "matchmaking with strangers"),
    ("*", "SendFinalResultStats", "scores sent to others"),
    ("*", "SendGameplayStatPacket", "scores sent to others"),
    ("*", "SendOnlinePlayData", "scores sent to others"),
    ("*", "StartPerformanceServer", "official leaderboards"),
    ("*", "EndPerformanceServer", "official leaderboards"),
    ("*", "CancelPerformanceServer", "official leaderboards"),
    (
        "RebirthClient.Gameplay.Replay.PerformanceServerJson",
        "*",
        "official leaderboards",
    ),
    (
        "RebirthClient.Gameplay.Replay.PerformanceServerBinary",
        "*",
        "official leaderboards",
    ),
    (
        "RebirthClient.Gameplay.GameplayAnalyticsReporter",
        "TrySubmit",
        "statistics of the game's developer",
    ),
    (
        "RebirthClient.Common.Helpers.FileIntegrityHashCrypto",
        "*",
        "protected files",
    ),
    (
        "RebirthClient.Common.Cosmetics.CosmeticsManager",
        "Unlock",
        "unlocks",
    ),
    ("*", "UnlockAsStarterPedal", "unlocks"),
    (
        "RebirthClient.ReportMenu",
        "*",
        "reports about other players",
    ),
    (
        "RebirthClient.Menu.ChangeDisplayNameMenu.ChangeDisplayName",
        "OnUpdatePressed",
        "the player's account",
    ),
    (
        "RebirthClient.Menu.ChangeDisplayNameMenu.ChangeDisplayName",
        "SaveDisplayName",
        "the player's account",
    ),
    (
        "RebirthClient.Menu.SettingsMenu.AvatarSelectMenu",
        "SaveAvatar",
        "the player's account",
    ),
    (
        "RebirthClient.Menu.SettingsMenu.AvatarSelectMenu",
        "SubmitAvatar",
        "the player's account",
    ),
    (
        "RebirthClient.Menu.SettingsMenu.PlayerProfile",
        "TrySaveAvatar",
        "the player's account",
    ),
];

/// Free to ask, but a patch must not change the answer.
pub const ONLY_TO_READ: &[(&str, &str, &str)] = &[
    (
        "RebirthClient.Common.Cosmetics.CosmeticsManager",
        "IsAvailable",
        "unlocks",
    ),
    (
        "RebirthClient.Common.Cosmetics.Cosmetic",
        "IsAvailable",
        "unlocks",
    ),
    ("*", "IsInspirationUnlocked", "unlocks"),
    ("*", "GetInspirationUnlock", "unlocks"),
];

/// Notes, scoring, health and modifiers.
pub const PLAY_NAMESPACES: &[&str] = &["RebirthCommon.Engine", "RebirthCommon.Parsing"];

/// The same outside the engine.
pub const PLAY_MEMBERS: &[(&str, &str)] = &[
    ("RebirthClient.Gameplay.GameplayManager", "SetSongSpeed"),
    (
        "RebirthClient.Gameplay.GameplayManager",
        "AdjustSongSpeedPercentage",
    ),
    (
        "RebirthClient.Gameplay.GameplayManager",
        "UpdateGameplayLogic",
    ),
    ("RebirthClient.Common.Song.SongNode", "LoadChart"),
    ("UnityEngine.Time", "set_timeScale"),
];

/// A member of the game under its own names.
#[derive(Debug, Clone, Copy)]
pub struct GameName<'a> {
    namespace: &'a str,
    /// ``Ns.Outer`1+Inner``
    ty: &'a str,
    member: &'a str,
}

/// How a mod touches a member of the game.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Touch {
    /// `returns_nothing`: then it is there for what it does.
    Call { returns_nothing: bool },
    /// `can_change`: it can do more than watch.
    Patch { can_change: bool },
}

fn is_below(namespace: &str, start: &str) -> bool {
    namespace
        .strip_prefix(start)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
}

impl<'a> GameName<'a> {
    pub fn new(ty: &'a str, member: &'a str) -> Self {
        let outer = ty.split('+').next().unwrap_or(ty);
        Self {
            namespace: outer.rfind('.').map_or("", |at| &ty[..at]),
            ty,
            member,
        }
    }

    fn is(&self, ty: &str, member: &str) -> bool {
        let is_type = if ty == "*" {
            is_below(self.namespace, "RebirthClient")
        } else {
            self.ty == ty
        };
        is_type && (member == "*" || is_named(self.member, member))
    }

    /// `IsHost`, `HasRoom`
    fn is_question(&self) -> bool {
        ["Is", "Has", "Can"].iter().any(|start| {
            self.member
                .strip_prefix(start)
                .is_some_and(|rest| rest.starts_with(|next: char| next.is_uppercase()))
        })
    }

    pub fn is_service(&self) -> bool {
        SERVICE_NAMESPACES
            .iter()
            .any(|start| is_below(self.namespace, start))
    }

    /// Whether it is about friends and parties, where an id is the one of an account.
    pub fn is_online(&self) -> bool {
        ONLINE_NAMESPACES
            .iter()
            .any(|start| is_below(self.namespace, start))
            || self.ty == SERVICE_EVENTS
    }

    /// Whether a name in this place, of the member itself or a parameter, is one for a secret.
    pub fn is_secret(&self, name: &str) -> bool {
        if !is_below(self.namespace, "RebirthClient") {
            return false;
        }
        let words = words(name);
        let is_id = self.ty == USER && words.iter().any(|word| word == "id");
        let words: Vec<&str> = words
            .iter()
            .map(|word| word.strip_suffix('s').unwrap_or(word))
            .collect();
        let text = format!(" {} ", words.join(" "));
        is_id
            || SECRETS
                .iter()
                .any(|secret| text.contains(&format!(" {secret} ")))
    }

    fn is_event(&self) -> bool {
        ["add_", "remove_"]
            .iter()
            .any(|start| self.member.starts_with(start))
    }

    /// What this belongs to, if mods have to stay away from it.
    pub fn out_of_reach(&self, touch: Touch) -> Option<&'static str> {
        let changes = !matches!(touch, Touch::Patch { can_change: false });
        let outer = self.ty.split('+').next().unwrap_or(self.ty);
        if ACCOUNT_TYPES.contains(&outer) || self.is_secret(self.member) {
            return Some("the player's account");
        }
        if self.is_service() {
            return Some("the game's online service");
        }
        if self.is_online() {
            // Being told that something arrived is as harmless as looking at it.
            let is_read = self.member.starts_with("get_") || self.is_question() || self.is_event();
            return (!is_read && changes
                || is_read && matches!(touch, Touch::Patch { can_change: true }))
            .then_some("the game's online service");
        }
        let find = |list: &[(&str, &str, &'static str)]| {
            list.iter()
                .find(|(ty, member, _)| self.is(ty, member))
                .map(|(_, _, what)| *what)
        };
        match touch {
            _ if !changes => None,
            Touch::Patch { .. } => find(OUT_OF_REACH).or_else(|| find(ONLY_TO_READ)),
            Touch::Call { .. } => find(OUT_OF_REACH),
        }
    }

    /// Whether a party would play something else because of this.
    pub fn changes_play(&self, touch: Touch) -> bool {
        let is_play = PLAY_NAMESPACES
            .iter()
            .any(|start| is_below(self.namespace, start));
        match touch {
            Touch::Patch { can_change } => can_change && (is_play || self.is_play_member()),
            Touch::Call { returns_nothing } => {
                let is_harmless = self.member == ".ctor" || self.is_event();
                self.is_play_member() || is_play && returns_nothing && !is_harmless
            }
        }
    }

    fn is_play_member(&self) -> bool {
        PLAY_MEMBERS.iter().any(|(ty, member)| self.is(ty, member))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name(ty: &'static str, member: &'static str) -> GameName<'static> {
        GameName::new(ty, member)
    }

    const CALL: Touch = Touch::Call {
        returns_nothing: true,
    };
    const WATCH: Touch = Touch::Patch { can_change: false };
    const CHANGE: Touch = Touch::Patch { can_change: true };

    #[test]
    fn online_play_can_be_watched_but_not_touched() {
        for service in [
            "RebirthApiClient.Unity.RebirthApiManager",
            "RebirthClient.Common.ApiClient.OAuth.X",
        ] {
            let logged_in = name(service, "get_IsLoggedIn");
            assert!(
                [CALL, WATCH, CHANGE]
                    .iter()
                    .all(|touch| logged_in.out_of_reach(*touch).is_some())
            );
        }
        let menu = |member| name("RebirthClient.Menu.X", member).out_of_reach(CALL);
        assert!(menu("set__tokenCount").is_none() && menu("get__loginPassword").is_some());
        assert!(menu("get_FriendCode").is_some() && menu("get_GameServer").is_some());
        assert!(name("RebirthClient.Menu.X", "Bind").is_secret("authTokens"));
        assert!(!name("RebirthClient.Menu.X", "Bind").is_secret("cancellationToken"));
        assert!(!name("RebirthCommon.Engine.X", "Bind").is_secret("accountId"));
        let social = |member| {
            name("RebirthClient.Common.Players.Network.SocialManager", member).out_of_reach(CALL)
        };
        assert!(
            social("ReportPlayer").is_some()
                && social("IsHost").is_none()
                && social("Issue").is_some()
        );
        assert!(social("get_RoomHost").is_none() && social("get_RoomId").is_some());
        assert!(name(SERVICE_EVENTS, "OnRoomInvite").is_online());
        let user = |member| name(USER, member).out_of_reach(CALL);
        assert!(user("get_DisplayName").is_none() && user("get_Valid").is_none());
        for id in [
            "get_Id",
            "get_IdSteam",
            "get_<Id>k__BackingField",
            "get_DisplayNameWithPlatformId",
        ] {
            assert!(user(id).is_some(), "{id}");
        }
        assert!(
            name("RebirthClient.Menu.SendCodeWindow", "ValidateEmail")
                .out_of_reach(WATCH)
                .is_some()
        );
        assert!(
            name("RebirthClient.Gameplay.GameplayManager", "FinishSong")
                .out_of_reach(CHANGE)
                .is_none()
        );
        let available = name("RebirthClient.Common.Cosmetics.Cosmetic", "IsAvailable");
        assert!(available.out_of_reach(CALL).is_none() && available.out_of_reach(CHANGE).is_some());
    }

    #[test]
    fn only_changes_to_the_engine_concern_the_party() {
        let reset = name("RebirthCommon.Engine.Band", "Reset");
        assert!(
            reset.changes_play(CALL) && reset.changes_play(CHANGE) && !reset.changes_play(WATCH)
        );
        let score = name("RebirthCommon.Engine.Band", "GetScore");
        assert!(!score.changes_play(Touch::Call {
            returns_nothing: false
        }));
        assert!(!name("RebirthCommon.Engine.Band", "add_OnScore").changes_play(CALL));
        assert!(!name("RebirthCommon.EngineRoom.Lamp", "Reset").changes_play(CALL));
        assert!(name("UnityEngine.Time", "set_timeScale").changes_play(CALL));
    }
}
