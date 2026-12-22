//! What mods are kept away from: everything outside the game. There is nothing a mod can ask for, and
//! nothing a player can allow. The internet is only open through Patchbay, see [`crate::internet`].
//!
//! `patchbay-check` looks for ways out in the code of a mod and refuses it if there is one. Here is
//! what that check and the start of the game have to agree on.

/// What a player has to know before installing a mod.
pub const FOR_PLAYERS: &str = "Mods run in a sandbox. They can change the game, but they cannot open your files, \
                               start programs or reach anything else on your PC. A mod can only use the internet \
                               for the sites it lists.";

/// A way out of the game that is closed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum WayOut {
    Files,
    /// The internet without Patchbay.
    Network,
    /// Native code and raw memory, for which no other rule counts.
    Native,
    /// What only turns out while the mod runs, so that no check can see it, and libraries nobody has
    /// opened for mods.
    Dynamic,
    /// Other programs, and what belongs to all of them: the browser, the clipboard, the microphone.
    Process,
}

impl WayOut {
    pub const ALL: [Self; 5] = [
        Self::Files,
        Self::Network,
        Self::Native,
        Self::Dynamic,
        Self::Process,
    ];

    /// Completes "the mod ...", for players.
    pub fn description(self) -> &'static str {
        match self {
            Self::Files => "reaches for files of this computer",
            Self::Network => "goes to the internet without Patchbay",
            Self::Native => "gets around the checks with native code or raw memory",
            Self::Dynamic => "uses parts of .NET or of the game that are closed to mods",
            Self::Process => "reaches for other programs or devices",
        }
    }

    /// Where an assembly of the .NET base library leads (name without `.dll`), if that is all it is
    /// for. No mod gets these: the runtime does not load them for its code, and most are not even there.
    pub fn through_assembly(assembly: &str) -> Option<Self> {
        let is = |name: &str| {
            assembly
                .strip_prefix(name)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
        };
        if is("System.Net") || is("System.IO.Pipes") || is("System.ServiceModel") {
            Some(Self::Network)
        } else if is("System.Diagnostics.Process")
            || is("System.ServiceProcess")
            // `Interaction.Shell` starts programs.
            || is("Microsoft.VisualBasic")
        {
            Some(Self::Process)
        } else if is("Microsoft.Win32.Registry") || is("System.IO.FileSystem.Watcher") {
            Some(Self::Files)
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn some_assemblies_are_nothing_but_a_way_out() {
        for (assembly, way) in [
            ("System.Net", Some(WayOut::Network)),
            ("System.Net.Sockets", Some(WayOut::Network)),
            ("System.IO.Pipes", Some(WayOut::Network)),
            ("System.IO.Pipelines", None),
            ("System.Diagnostics.Process", Some(WayOut::Process)),
            ("Microsoft.VisualBasic.Core", Some(WayOut::Process)),
            ("Microsoft.Win32.Registry", Some(WayOut::Files)),
            ("Microsoft.Win32.Primitives", None),
            ("System.Runtime", None),
            ("System.Networking", None),
        ] {
            assert_eq!(WayOut::through_assembly(assembly), way, "{assembly}");
        }
    }
}
