//! The invented mods of the demo.

use super::art;
use patchbay_core::diagnostic::Diagnostic;
use patchbay_core::files::write_atomic;
use patchbay_core::registry::Trust;
use std::path::Path;

pub struct Sample {
    pub id: &'static str,
    name: &'static str,
    description: &'static str,
    author: &'static str,
    tags: &'static [&'static str],
    side: &'static str,
    pub trust: Trust,
    /// Days since it was published, and the number, oldest first.
    pub versions: &'static [(u32, &'static str)],
    /// The sites it connects to since its newest version.
    hosts: &'static [&'static str],
    /// Further sections of the manifest.
    extra: &'static str,
    /// Why it does not work with the installed game.
    pub broken: Option<&'static str>,
    pub is_tested: bool,
    /// Of its content, in KB.
    size: usize,
}

const USUAL: Sample = Sample {
    id: "",
    name: "",
    description: "",
    author: "",
    tags: &[],
    side: "client",
    trust: Trust::Checked,
    versions: &[(20, "1.0.0")],
    hosts: &[],
    extra: "",
    broken: None,
    is_tested: true,
    size: 40,
};

pub const MODS: [Sample; 16] = [
    Sample {
        id: "ann_k.neon_frets",
        name: "Neon Frets",
        description: "Glowing notes that fade into the colour of your streak.",
        author: "Ann K.",
        tags: &["visual"],
        trust: Trust::Reviewed,
        versions: &[(160, "1.0.0"), (64, "1.1.0"), (2, "1.2.0")],
        extra: "[dependencies]\n\"patchlab.noteskins\" = \">=1.2, <2\"\n\
                [optional]\n\"tess.crowd_meter\" = \">=0.3\"\n\
                [conflicts]\n\"nova.stage_fog\" = { version = \"*\", reason = \"Fog hides the glow.\" }\n",
        size: 3200,
        ..USUAL
    },
    Sample {
        id: "patchlab.noteskins",
        name: "Note Skins",
        description: "Lets other mods change how notes look. Does nothing on its own.",
        author: "Patch Lab",
        tags: &["library", "visual"],
        trust: Trust::Reviewed,
        versions: &[(200, "1.0.0"), (30, "1.3.1")],
        ..USUAL
    },
    Sample {
        id: "ravi.double_notes",
        name: "Double Notes",
        description: "Doubles every single note. Twice the work, twice the fun, same song.",
        author: "Ravi",
        tags: &["gameplay", "charts"],
        side: "lobby",
        versions: &[(40, "1.0.0"), (9, "1.1.0")],
        ..USUAL
    },
    Sample {
        id: "mika.practice_loop",
        name: "Practice Loop",
        description: "Repeat a part of a song until your fingers know it, at any speed.",
        author: "Mika",
        tags: &["practice", "tools"],
        trust: Trust::Reviewed,
        versions: &[(90, "2.0.0"), (12, "2.1.0")],
        size: 900,
        ..USUAL
    },
    Sample {
        id: "tess.crowd_meter",
        name: "Crowd Meter",
        description: "Shows how much the crowd likes you right now, as a small needle.",
        author: "Tess",
        tags: &["ui"],
        versions: &[(33, "0.4.0")],
        ..USUAL
    },
    Sample {
        id: "otto.stream_overlay",
        name: "Stream Overlay",
        description: "Shows the chat of your stream next to the highway, and lets it vote for the next song.",
        author: "Otto",
        tags: &["tools"],
        versions: &[(70, "1.0.0"), (5, "1.4.0")],
        hosts: &["irc-ws.chat.twitch.tv", "api.twitch.tv"],
        size: 1500,
        ..USUAL
    },
    Sample {
        id: "lou.quiet_menu",
        name: "Quiet Menu",
        description: "Turns the music in the menus down while friends are talking.",
        author: "Lou",
        tags: &["audio"],
        trust: Trust::Reviewed,
        versions: &[(75, "1.0.2")],
        ..USUAL
    },
    Sample {
        id: "kit.big_note_text",
        name: "Big Note Text",
        description: "Larger texts and stronger colours for everybody who sits far away.",
        author: "Kit",
        tags: &["ui", "visual"],
        trust: Trust::Reviewed,
        versions: &[(15, "1.0.0")],
        ..USUAL
    },
    Sample {
        id: "nova.stage_fog",
        name: "Stage Fog",
        description: "Thick fog and slow light for the quiet songs.",
        author: "Nova",
        tags: &["stage", "visual"],
        versions: &[(130, "0.9.0")],
        broken: Some("the last update removed `StageLights.SetDensity`"),
        ..USUAL
    },
    Sample {
        id: "sam_t.latency_helper",
        name: "Latency Helper",
        description: "Measures the delay of your guitar and television and suggests a setting.",
        author: "Sam T.",
        tags: &["controls", "fix"],
        versions: &[(24, "1.2.3")],
        size: 600,
        ..USUAL
    },
    Sample {
        id: "ravi.strict_timing",
        name: "Strict Timing",
        description: "A smaller hit window for those who find everything too easy.",
        author: "Ravi",
        tags: &["gameplay"],
        side: "lobby",
        versions: &[(18, "1.0.0")],
        ..USUAL
    },
    Sample {
        id: "rumi.golden_notes",
        name: "Golden Notes",
        description: "Every tenth note is golden and counts three times. Do not miss it.",
        author: "Rumi",
        tags: &["gameplay"],
        side: "lobby",
        trust: Trust::Reviewed,
        versions: &[(50, "1.0.0"), (14, "1.1.0")],
        extra: "[dependencies]\n\"patchlab.noteskins\" = \">=1.0, <2\"\n",
        ..USUAL
    },
    Sample {
        id: "juno.photo_mode",
        name: "Photo Mode",
        description: "Stop the show, move the camera freely and take a picture of your band.",
        author: "Juno",
        tags: &["stage", "tools"],
        versions: &[(48, "1.1.0")],
        size: 1200,
        ..USUAL
    },
    Sample {
        id: "bo_w.hud_tweaks",
        name: "HUD Tweaks",
        description: "Move, resize or hide every part of the display during a song.",
        author: "Bo W.",
        tags: &["ui"],
        versions: &[(60, "1.0.0"), (6, "1.1.0")],
        ..USUAL
    },
    Sample {
        id: "jo_m.session_stats",
        name: "Session Stats",
        description: "How many notes, how many songs, how long: a summary when you stop playing.",
        author: "Jo M.",
        tags: &["ui", "tools"],
        versions: &[(1, "0.2.0")],
        is_tested: false,
        ..USUAL
    },
    Sample {
        id: "the_long_tail.everything_everywhere",
        name: "Everything Everywhere: The Complete Rehearsal Room Pack",
        description: "Forty small changes to menus, lights, sounds, colours and texts in one mod, \
                      each of which can be switched on and off on its own in its settings, with \
                      presets.",
        author: "The Long Tail Collective of Rehearsal Rooms",
        tags: &["content", "ui", "audio", "visual"],
        versions: &[(3, "3.0.0-beta.2")],
        is_tested: false,
        size: 5200,
        ..USUAL
    },
];

/// Writes the folder an author would have.
pub fn write(folder: &Path, sample: &Sample, version: &str) -> Result<(), Diagnostic> {
    let Sample {
        id,
        name,
        description,
        author,
        side,
        extra,
        ..
    } = sample;
    let short = id.split_once('.').map_or(*id, |(_, short)| short);
    let manifest = format!(
        "[mod]\nid = \"{id}\"\nname = \"{name}\"\nversion = \"{version}\"\n\
         description = \"{description}\"\nauthors = [\"{author}\"]\nlicense = \"MIT\"\n\
         website = \"https://example.com/{short}\"\ntags = {:?}\nside = \"{side}\"\n\
         icon = \"icon.png\"\nreadme = \"README.md\"\n\n[code]\nmain = \"{short}.dll\"\n\n\
         [game]\npatchbay = \">=0.1, <0.2\"\n\n{extra}",
        sample.tags
    );
    // The version before did with one less, so that an update has something to say.
    let is_newest = sample
        .versions
        .last()
        .is_none_or(|(_, newest)| *newest == version);
    let hosts = &sample.hosts[..sample.hosts.len().saturating_sub(usize::from(!is_newest))];
    let manifest = match hosts {
        [] => manifest,
        _ => format!("{manifest}[internet]\nhosts = {hosts:?}\n"),
    };
    let number = MODS
        .iter()
        .position(|other| other.id == *id)
        .unwrap_or(MODS.len());
    write_atomic(&folder.join("patchbay.toml"), manifest.as_bytes())?;
    write_atomic(&folder.join("icon.png"), &art::icon(number))?;
    write_atomic(&folder.join("README.md"), readme(sample).as_bytes())?;
    let dll = managed_dll(&format!("{id} {version}"));
    write_atomic(&folder.join(format!("{short}.dll")), &dll)?;
    write_atomic(&folder.join("content.bin"), &noise(sample.size * 1000))
}

pub fn write_local(folder: &Path, id: &'static str) -> Result<(), Diagnostic> {
    let sample = Sample {
        id,
        name: "My First Mod",
        description: "Says hello when the menu opens.",
        author: "Me",
        ..USUAL
    };
    write(folder, &sample, "0.1.0")
}

fn readme(sample: &Sample) -> String {
    let Sample {
        name, description, ..
    } = sample;
    if sample.id != "ann_k.neon_frets" {
        return format!(
            "# {name}\n\n{description}\n\n## How to use it\n\n1. Install it and start the game.\n\
             2. Open **Mods** in the main menu to change its settings.\n\n## Questions\n\n\
             Write to the author on the [website](https://example.com)."
        );
    }
    format!(
        "# {name}\n\n{description} Made for dark rooms and long evenings.\n\n\
         ![Notes glowing in the dark](https://example.com/picture.png)\n\n\
         ## What it does\n\n- Notes glow, and the glow grows with your streak\n\
         - The highway stays *calm* when you miss\n- Works with every guitar, also with a controller\n\n\
         ## Settings\n\n| Setting | Default | Meaning |\n|---|---|---|\n\
         | `glow` | 0.8 | How bright it gets |\n| `fade` | 1.5 s | How long it stays |\n\
         | `calm` | on | No red flash after a miss |\n\n\
         You find them in the main menu under **Mods**, or in the file:\n\n\
         ```toml\nglow = 0.8\nfade = 1.5\ncalm = true\n```\n\n\
         > If the picture stutters, lower `glow` first.\n\n\
         ## Thanks\n\nTo [Patch Lab](https://example.com/patchlab) for the note skins, and to everybody \
         who tested it. Report mistakes on the [website](https://example.com/neon_frets).\n"
    )
}

/// The header of a .NET assembly followed by a text, which is all the package rules look at.
pub fn managed_dll(content: &str) -> Vec<u8> {
    let mut dll = vec![0; 0x200];
    dll[..2].copy_from_slice(b"MZ");
    dll[0x3c] = 0x80;
    dll[0x80..0x84].copy_from_slice(b"PE\0\0");
    let optional = 0x80 + 24;
    dll[optional..optional + 2].copy_from_slice(&0x20bu16.to_le_bytes());
    // Number of data directories, then the address of the .NET header.
    dll[optional + 108] = 16;
    dll[optional + 112 + 14 * 8 + 1] = 0x20;
    dll.extend(content.as_bytes());
    dll
}

/// Does not compress, so that a download takes a moment.
fn noise(length: usize) -> Vec<u8> {
    let mut state = 0x2545_f491u32;
    let step = |_| {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        state as u8
    };
    (0..length).map(step).collect()
}
