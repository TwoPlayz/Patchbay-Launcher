//! Changes the mods of the running game. The runtime asks for it with a file, see
//! [`patchbay_plan::request`], because only this program resolves, downloads and checks mods.

use crate::backend::{Backend, Installed, RegistryAddress, Shop, chosen_game_folder, newest};
use crate::widgets::{sentence, size};
use patchbay_core::diagnostic::{Diagnostic, codes};
use patchbay_core::files;
use patchbay_core::home::Settings;
use patchbay_core::instance::{Change, Instance, Planned, Shared, Step, StepKind};
use patchbay_core::manifest::{Side, is_confusing, is_https_address};
use patchbay_core::registry::{Compatibility, Trust};
use patchbay_core::{Manifest, ModId, Requirement, Task, Version};
use patchbay_plan::Mode;
use patchbay_plan::request::{Answer, Ask, Now, Offer, OfferState, Request};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;
use std::panic::{AssertUnwindSafe, catch_unwind};

/// More than a player can have in the list others see.
const MAX_MODS: usize = 64;
/// Letters of what a mod says for itself.
const MAX_REASON: usize = 160;
const MAX_NAME: usize = 60;

type Problems = Vec<Diagnostic>;

/// Does what the runtime asked for and writes the answer. Fails only if there is no request, or no
/// place for the answer.
pub fn answer(backend: &Backend, instance: &str) -> Result<(), Diagnostic> {
    // This also checks the name, which becomes a part of the paths.
    backend.instance(instance, false)?;
    let path = backend.home.request(instance);
    let text = files::read(&path)?;
    let request = Request::parse(&String::from_utf8_lossy(&text)).map_err(|problem| {
        let problem = format!("{} cannot be understood: {problem}", path.display());
        Diagnostic::new(&codes::INSTANCE_FILE, problem)
    })?;
    let result = catch_unwind(AssertUnwindSafe(|| respond(backend, instance, &request)));
    let failed = |problem| Answer {
        problem: Some(problem),
        ..Answer::new(&request)
    };
    let answer = match result {
        Ok(Ok(answer)) => answer,
        Ok(Err(problems)) => failed(explain(&problems)),
        Err(_) => failed("Patchbay made a mistake and stopped. Please try again.".to_owned()),
    };
    files::write_atomic(&backend.home.answer(instance), answer.to_json().as_bytes())
}

/// There is little room in the game, and the launcher shows everything at the next look.
fn explain(problems: &[Diagnostic]) -> String {
    let errors = problems.iter().filter(|problem| problem.is_error());
    let sentences: Vec<_> = errors
        .take(2)
        .map(|problem| sentence(&problem.message))
        .collect();
    sentences.join(" ")
}

fn respond(backend: &Backend, name: &str, request: &Request) -> Result<Answer, Problems> {
    let one = |problem| vec![problem];
    if let Ask::Open {
        address,
        by,
        reason,
    } = &request.ask
    {
        let agreed = open(backend, address, by, reason).map_err(one)?;
        return Ok(Answer {
            agreed,
            ..Answer::new(request)
        });
    }
    let settings = Settings::load(&backend.home).map_err(one)?;
    let folder = chosen_game_folder(&settings);
    let game = backend
        .find_game(folder.as_deref(), Task::quiet())
        .map_err(one)?;
    let instance = backend.instance(name, false).map_err(one)?;
    let work = Work {
        backend,
        address: RegistryAddress::of(&settings),
        game,
        instance,
    };
    let mut answer = Answer::new(request);
    match &request.ask {
        Ask::Look { mods } => work.get(mods, false, &mut answer)?,
        Ask::Get { mods } => work.get(mods, true, &mut answer)?,
        Ask::Suggest { id, by, reason } => work.suggest(id, by, reason, &mut answer)?,
        Ask::Open { .. } => unreachable!("it was answered before"),
    }
    Ok(answer)
}

struct Work<'a> {
    backend: &'a Backend,
    address: Option<RegistryAddress>,
    game: Installed,
    instance: Instance,
}

impl Work<'_> {
    /// A mod that another one would like to have. The player sees everything that would come with it
    /// and gets exactly that.
    fn suggest(
        &self,
        id: &str,
        by: &str,
        reason: &str,
        answer: &mut Answer,
    ) -> Result<(), Problems> {
        let not_found = |problem: String| vec![Diagnostic::new(&codes::MOD_NOT_FOUND, problem)];
        let id = parse(id)?;
        let installed = self.instance.find(&id);
        // What is there already needs no download, so there is no reason to wait for the internet.
        let shop = if installed.is_some() {
            self.remembered_shop()
        } else {
            self.shop()?
        };
        let shop = shop.as_ref();
        let (change, what) = match installed {
            Some(locked) if locked.enabled => {
                return Err(not_found(format!(
                    "{id} is there already. The Mods page says more"
                )));
            }
            Some(_) => (Change::Enable(id.clone()), "switch on"),
            None if shop.is_none() => {
                return Err(not_found(format!("there is no store to get {id} from")));
            }
            // The newest one, but no preview.
            None => (
                Change::Add {
                    id: id.clone(),
                    version: Requirement::any(),
                },
                "install",
            ),
        };
        let planned = self.plan(&[change], shop)?;
        let Some(version) = planned
            .result()
            .find(&id)
            .map(|locked| locked.version.clone())
        else {
            return Err(not_found(format!("{id} cannot be used")));
        };
        let (offer, _) = self
            .find(&id, &version, shop)
            .map_err(|problem| vec![problem])?;
        let name = &offer.name;
        if let Some(reason) = offer.reason {
            return Err(not_found(format!("{name} cannot be used. {reason}")));
        }
        let size = match planned.download_size {
            0 => String::new(),
            bytes => format!(" ({})", size(bytes)),
        };
        let mut question = format!(
            "{} would like to {what} {name} {version}{size}.",
            quiet(by, MAX_NAME)
        );
        question += &quoted(reason);
        let step = planned.steps.iter().find(|step| step.id == id);
        let more = step.and_then(Step::internet).into_iter();
        for line in more.chain(others(&planned, &BTreeSet::from([&id]))) {
            question = question + "\n\n" + &line;
        }
        question += if what == "install" {
            "\n\nDo you want to install it?"
        } else {
            "\n\nDo you want to switch it on?"
        };
        answer.agreed = self.backend.platform.ask(&question);
        if answer.agreed {
            answer.now = Some(self.apply(&planned, shop)?);
        }
        Ok(())
    }

    /// As it is now. `None` if the player has no store.
    fn shop(&self) -> Result<Option<Shop>, Problems> {
        let load = |address| self.backend.shop(address, Task::quiet());
        self.address
            .as_ref()
            .map(load)
            .transpose()
            .map_err(|problem| vec![problem])
    }

    /// The mods of a party. The registry says what they are, so that nobody can pass off any other
    /// mod as one the party needs.
    fn get(
        &self,
        mods: &BTreeMap<String, String>,
        is_for_real: bool,
        answer: &mut Answer,
    ) -> Result<(), Problems> {
        let valid = mods.iter().take(MAX_MODS).filter_map(|(id, version)| {
            Some((id.parse::<ModId>().ok()?, version.parse::<Version>().ok()?))
        });
        let valid: Vec<_> = valid.collect();
        let shop = if valid
            .iter()
            .all(|(id, version)| self.has(id, version).is_some())
        {
            self.remembered_shop()
        } else {
            self.shop()?
        };
        let shop = shop.as_ref();
        let mut found = Vec::new();
        for (id, version) in &valid {
            found.push(
                self.find(id, version, shop)
                    .map_err(|problem| vec![problem])?,
            );
        }
        let manifests: Vec<_> = found.iter().filter_map(|(_, m)| m.clone()).collect();
        let is_needed = |id: &ModId| manifests.iter().any(|m| m.dependencies.contains_key(id));
        // The game compares lobby mods and what they need, so it does not ask for anything else.
        let is_strange = |m: &Manifest| m.side != Side::Lobby && !is_needed(&m.id);
        found.retain(|(_, manifest)| !manifest.as_ref().is_some_and(is_strange));

        // Mods that others need come with them, unless the player has a say in them already.
        let is_own = |id: &ModId| !is_needed(id) || self.instance.wanted().contains_key(id);
        let mut changes = Vec::new();
        let in_store = |offer: &Offer| offer.state == OfferState::Store;
        let is_off = |offer: &Offer| offer.state == OfferState::Off;
        let entries: Vec<_> = valid
            .iter()
            .filter_map(|(id, version)| {
                let (offer, _) = found.iter().find(|(offer, _)| offer.id == id.as_str())?;
                Some((id, version, offer))
            })
            .collect();
        let wanted: Vec<_> = entries
            .iter()
            .filter(|(_, _, offer)| in_store(offer))
            .collect();
        if !wanted.is_empty() {
            let own = wanted
                .iter()
                .filter(|(id, ..)| is_own(id))
                .map(|(id, v, _)| (*id, *v));
            let all = wanted.iter().map(|(id, version, _)| (*id, *version));
            changes.push(Change::Import(
                set(own, all).map_err(|problem| vec![problem])?,
            ));
        }
        let off = entries.iter().filter(|(_, _, offer)| is_off(offer));
        changes.extend(off.map(|(id, ..)| Change::Enable((*id).clone())));

        if !changes.is_empty() {
            let planned = self.plan(&changes, shop)?;
            // The other mods in the instance may have asked for something else.
            for (id, version, offer) in &entries {
                let after = planned.result().find(id);
                let is_right = after.is_some_and(|m| m.enabled && m.version == **version);
                if (in_store(offer) || is_off(offer)) && !is_right {
                    let problem = format!(
                        "your other mods do not go together with {} {version}",
                        offer.name
                    );
                    return Err(vec![Diagnostic::new(&codes::NO_SOLUTION, problem)]);
                }
            }
            answer.download_size = planned.download_size;
            answer.also = others(&planned, &entries.iter().map(|(id, ..)| *id).collect());
            if is_for_real {
                answer.now = Some(self.apply(&planned, shop)?);
            }
            found
                .iter_mut()
                .for_each(|(offer, _)| warn(offer, &planned));
        } else if is_for_real {
            let problem = "none of these mods can be installed";
            return Err(vec![Diagnostic::new(&codes::MOD_NOT_FOUND, problem)]);
        }
        answer.offers = found.into_iter().map(|(offer, _)| offer).collect();
        Ok(())
    }

    /// Whether a mod is installed in this version, and on.
    fn has(&self, id: &ModId, version: &Version) -> Option<OfferState> {
        let locked = self
            .instance
            .find(id)
            .filter(|locked| locked.version == *version)?;
        Some(match locked.enabled {
            false => OfferState::Off,
            true if locked.trust == Trust::Local => return None,
            true => OfferState::Here,
        })
    }

    /// Fails if the registry cannot be asked.
    fn find(
        &self,
        id: &ModId,
        version: &Version,
        shop: Option<&Shop>,
    ) -> Result<(Offer, Option<Manifest>), Diagnostic> {
        let mut offer = Offer {
            id: id.to_string(),
            version: version.to_string(),
            name: id.to_string(),
            state: OfferState::Unknown,
            reason: None,
            warnings: Vec::new(),
        };
        let refuse = |mut offer: Offer, reason: String| {
            (offer.state, offer.reason) = (OfferState::Refused, Some(reason));
            Ok((offer, None))
        };
        let own = self
            .instance
            .manifest(id, &self.backend.home)
            .ok()
            .flatten();
        let own = own.filter(|manifest| manifest.version == *version);
        if let Some(manifest) = &own {
            offer.name = manifest.name.clone();
        }
        let withdrawn = shop.and_then(|shop| shop.advisories.find(id, version));
        if let Some(state) = self.has(id, version).filter(|_| own.is_some()) {
            if let Some(advisory) = withdrawn {
                return refuse(offer, format!("Withdrawn for safety: {}", advisory.reason));
            }
            offer.state = state;
            return Ok((offer, own));
        }
        let versions = shop
            .map(|shop| shop.catalog.versions(id, Task::quiet()))
            .transpose()?;
        let versions = versions
            .flatten()
            .map(|list| list.versions)
            .unwrap_or_default();
        if let Some(last) = versions
            .iter()
            .map(|entry| &entry.manifest)
            .max_by_key(|m| &m.version)
        {
            offer.name = last.name.clone();
        }
        if let Some(advisory) = withdrawn {
            return refuse(offer, format!("Withdrawn for safety: {}", advisory.reason));
        }
        let Some(entry) = versions
            .into_iter()
            .find(|entry| entry.manifest.version == *version)
        else {
            // The own mod is on already, but it is another build of a mod no registry has.
            offer.state = if own.is_some() {
                OfferState::Here
            } else {
                OfferState::Unknown
            };
            return Ok((offer, own));
        };
        if self
            .instance
            .find(id)
            .is_some_and(|locked| locked.sha256 == entry.sha256)
        {
            // The file on this computer is the very package the registry has.
            offer.state = OfferState::Here;
            return Ok((offer, own));
        }
        if entry.yanked {
            return refuse(
                offer,
                "Its author no longer offers this version.".to_owned(),
            );
        }
        if let Some(Compatibility::Broken { reason }) =
            shop.and_then(|shop| shop.games.compatibility(&entry, &self.game.build))
        {
            return refuse(
                offer,
                format!("It does not work with this version of the game: {reason}"),
            );
        }
        offer.state = OfferState::Store;
        Ok((offer, Some(entry.manifest)))
    }

    fn remembered_shop(&self) -> Option<Shop> {
        self.backend.remembered_shop(self.address.as_ref()?)
    }

    fn plan(&self, changes: &[Change], shop: Option<&Shop>) -> Result<Planned, Problems> {
        let (catalog, build) = (shop.map(|shop| &shop.catalog), Some(&*self.game.build));
        let changes: Vec<_> = [Change::KeepLocal].iter().chain(changes).cloned().collect();
        self.backend
            .plan(&self.instance, &changes, catalog, build, Task::quiet())
    }

    /// Changes the instance only if the game would also start with it.
    fn apply(&self, planned: &Planned, shop: Option<&Shop>) -> Result<Now, Problems> {
        let (catalog, build) = (shop.map(|shop| &shop.catalog), Some(&*self.game.build));
        let one = |problem| vec![problem];
        self.backend
            .apply(planned, catalog, build, Task::quiet())
            .map_err(one)?;
        // Most of what is checked are the files, and new ones have only arrived now.
        let checked = self
            .backend
            .check(&self.instance.name, &self.game, catalog, Task::quiet());
        match checked.map(|prepared| prepared.plan.mode) {
            Ok(Mode::Play(play)) => Ok(Now {
                framework: play.framework,
                mods: play.mods,
                off: play.off,
            }),
            Ok(Mode::Index { .. }) => unreachable!("this is only made for looking at the game"),
            Err(problems) => {
                self.instance.restore().map_err(one)?;
                Err(problems)
            }
        }
    }
}

/// Opens a page for a mod if the player says yes.
fn open(backend: &Backend, address: &str, by: &str, reason: &str) -> Result<bool, Diagnostic> {
    if !is_https_address(address) {
        return Err(Diagnostic::new(
            &codes::LAUNCH_FAILED,
            "this is no page on the internet",
        ));
    }
    let question = format!(
        "{} would like to open a page in your browser.{}\n\n{address}\n\nDo you want to open it?",
        quiet(by, MAX_NAME),
        quoted(reason)
    );
    let agreed = backend.platform.ask(&question);
    if agreed {
        backend.platform.open_page(address)?;
    }
    Ok(agreed)
}

/// What a mod says, so that nobody takes it for something Patchbay says.
fn quoted(reason: &str) -> String {
    match quiet(reason, MAX_REASON) {
        reason if reason.is_empty() => String::new(),
        reason => format!(" It says: \"{reason}\""),
    }
}

/// One line without anything that would change how the text around it reads.
fn quiet(text: &str, limit: usize) -> String {
    let words: Vec<_> = text.split_whitespace().collect();
    let shown = |c: &char| !is_confusing(*c);
    let mut quiet: String = words
        .join(" ")
        .chars()
        .filter(shown)
        .take(limit + 1)
        .collect();
    if quiet.chars().count() > limit {
        quiet.pop();
        quiet += "...";
    }
    quiet.replace('"', "'")
}

fn parse(id: &str) -> Result<ModId, Problems> {
    id.parse()
        .map_err(|problem| vec![Diagnostic::new(&codes::MOD_NOT_FOUND, problem)])
}

/// Says where a mod connects to if its files are new here.
fn warn(offer: &mut Offer, planned: &Planned) {
    let step = planned
        .steps
        .iter()
        .find(|step| step.id.as_str() == offer.id);
    offer.warnings.extend(step.and_then(Step::internet));
}

/// What happens to mods nobody named, one sentence each.
fn others(planned: &Planned, named: &BTreeSet<&ModId>) -> Vec<String> {
    let others = planned
        .steps
        .iter()
        .filter(|step| !named.contains(&step.id));
    others
        .map(|step| {
            let name = &step.name;
            let text = match &step.kind {
                StepKind::Install(version) => format!("{name} {version} is installed too."),
                StepKind::Replace { from, to } => format!("{name} changes from {from} to {to}."),
                StepKind::Reinstall(_) => format!("{name} is repaired."),
                StepKind::Remove(_) => format!("{name} is removed."),
                StepKind::Enable => format!("{name} is switched on too."),
                StepKind::Disable => format!("{name} is switched off too."),
            };
            step.internet()
                .into_iter()
                .fold(text, |text, internet| text + " " + &internet)
        })
        .collect()
}

/// These versions now, updates later.
fn set<'a>(
    own: impl Iterator<Item = (&'a ModId, &'a Version)>,
    all: impl Iterator<Item = (&'a ModId, &'a Version)>,
) -> Result<Shared, Diagnostic> {
    let mut text = String::from("format = 1\nname = \"party\"\n");
    for (id, version) in own {
        let accepted = newest(version);
        let _ = write!(
            text,
            "[mods.\"{id}\"]\nversion = \"{accepted}\"\nenabled = true\n"
        );
    }
    text.push_str("[versions]\n");
    for (id, version) in all {
        let _ = writeln!(text, "\"{id}\" = \"{version}\"");
    }
    Shared::parse(&text)
}
