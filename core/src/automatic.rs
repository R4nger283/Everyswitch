//! Scenes that come by themselves: while a game is running, or every night.
//!
//! What was there before is written down, so it comes back even if the computer was turned off meanwhile.

use std::collections::HashSet;
use std::sync::{Condvar, Mutex, PoisonError};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::scenes::{self, Scene};
use crate::{command_box, processes, storage, t, time};

/// How often to look while a program can bring a scene.
const PROGRAMS: Duration = Duration::from_secs(4);
/// And how often while only the clock can.
const CLOCK: Duration = Duration::from_secs(20);
/// Some games close and start again on their way. Only the second look without them counts.
const LOOKS: u8 = 2;

const FILE: &str = "automatic.json";

/// A scene that came by itself.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Active {
    scene: String,
    /// What comes back when it goes. Nothing, once the user has chosen something else meanwhile.
    before: Option<Scene>,
    /// Looks in a row at which it had no reason to be here.
    #[serde(default)]
    missed: u8,
}

/// Held while the file is read and written again.
static FILE_LOCK: Mutex<()> = Mutex::new(());
static CHANGED: Mutex<bool> = Mutex::new(false);
static WAKE: Condvar = Condvar::new();

/// The scenes that came by themselves, the last one at the end.
pub fn active() -> Vec<String> {
    storage::read::<Vec<Active>>(FILE).into_iter().map(|active| active.scene).collect()
}

/// The user chose a scene by hand. From now on that counts, and nothing older comes back.
pub fn user_has_chosen() {
    let _guard = FILE_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    let mut active: Vec<Active> = storage::read(FILE);
    if active.iter().any(|active| active.before.is_some()) {
        active.iter_mut().for_each(|active| active.before = None);
        let _ = storage::write(FILE, &active);
    }
}

/// The scenes have changed, so there may be more to watch, or less.
pub fn look_again() {
    *CHANGED.lock().unwrap_or_else(PoisonError::into_inner) = true;
    WAKE.notify_all();
}

/// Watches for as long as the program runs, and sleeps while no scene comes by itself. `heard` gets what happened.
pub fn watch(heard: impl Fn(&str) + Send + 'static) {
    std::thread::spawn(move || {
        loop {
            let pause = look(&heard);
            let changed = CHANGED.lock().unwrap_or_else(PoisonError::into_inner);
            let mut changed = match pause {
                Some(pause) => {
                    let woken = WAKE.wait_timeout_while(changed, pause, |changed| !*changed);
                    woken.unwrap_or_else(PoisonError::into_inner).0
                }
                None => WAKE.wait_while(changed, |changed| !*changed).unwrap_or_else(PoisonError::into_inner),
            };
            *changed = false;
        }
    });
}

/// Looks once, and says how long to wait for the next time. `None`: until something changes.
fn look(heard: &impl Fn(&str)) -> Option<Duration> {
    let scenes = scenes::list();
    let by_program = scenes.iter().any(|scene| !scene.when.programs.is_empty());
    let by_clock = scenes.iter().any(|scene| scene.when.hours.is_some());
    let _guard = FILE_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    let mut active: Vec<Active> = storage::read(FILE);
    if !by_program && !by_clock && active.is_empty() {
        return None;
    }
    let running = if by_program { processes::names() } else { HashSet::new() };
    let minute = (time::second_of_the_day() / 60) as u16;
    let wanted: Vec<&Scene> = scenes.iter().filter(|scene| has_reason(scene, &running, minute)).collect();
    let before = active.clone();
    let mut news = Vec::new();
    for step in steps(&mut active, &wanted) {
        match step {
            Step::Restore(scene) => {
                let _ = scene.set();
                news.push(t!("{0}: off", scene.name));
            }
            Step::Leave(name) => news.push(t!("{0}: off", name)),
            Step::Apply(name) => {
                let Some(scene) = wanted.iter().find(|scene| scene.name == name) else { continue };
                let memory = scene.before().ok();
                let failed = scene.set().unwrap_or_default();
                if let Some(active) = active.iter_mut().find(|active| active.scene == name) {
                    active.before = memory;
                }
                news.push(command_box::failure_text(&name, &failed).unwrap_or_default());
            }
        }
    }
    if active != before {
        let _ = storage::write(FILE, &active);
    }
    // Whoever hears it may read the file.
    news.iter().for_each(|text| heard(text));
    Some(if by_program || !active.is_empty() { PROGRAMS } else { CLOCK })
}

fn has_reason(scene: &Scene, running: &HashSet<String>, minute: u16) -> bool {
    scene.when.programs.iter().any(|program| running.contains(&processes::file_id(&program.file)))
        || scene.when.hours.is_some_and(|hours| hours.contain(minute))
}

/// What has to be done, in this order.
#[derive(Debug, PartialEq)]
enum Step {
    /// The scene goes, and this comes back.
    Restore(Scene),
    /// The scene goes, but another one covers it or the user has chosen something else.
    Leave(String),
    Apply(String),
}

/// Brings the list up to date. The scenes lie on top of each other: the last one that came is the one that shows.
fn steps(active: &mut Vec<Active>, wanted: &[&Scene]) -> Vec<Step> {
    let mut steps = Vec::new();
    let mut at = active.len();
    while at > 0 {
        at -= 1;
        if wanted.iter().any(|scene| scene.name == active[at].scene) {
            active[at].missed = 0;
            continue;
        }
        active[at].missed += 1;
        if active[at].missed < LOOKS {
            continue;
        }
        let mut gone = active.remove(at);
        if let Some(before) = &mut gone.before {
            // What a scene above this one covers can only come back when that one goes too.
            for above in active[at..].iter_mut().filter_map(|above| above.before.as_mut()) {
                before.hand_over(above);
            }
        }
        steps.push(match gone.before.filter(|before| !before.changes_nothing()) {
            Some(before) => Step::Restore(before),
            None => Step::Leave(gone.scene),
        });
    }
    for scene in wanted {
        if !active.iter().any(|active| active.scene == scene.name) {
            active.push(Active { scene: scene.name.clone(), before: None, missed: 0 });
            steps.push(Step::Apply(scene.name.clone()));
        }
    }
    steps
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scenes::{Hours, Trigger, When};

    fn scene(name: &str) -> Scene {
        Scene { name: name.into(), volume: Some(0.5), ..Default::default() }
    }

    /// Looks as often as it takes for a scene to go.
    fn settle(active: &mut Vec<Active>, wanted: &[&Scene]) -> Vec<Step> {
        (0..LOOKS).flat_map(|_| steps(active, wanted)).collect()
    }

    #[test]
    fn reasons() {
        let mut game = scene("Game");
        game.when = When { programs: vec![Trigger { name: "CS2".into(), file: "cs2.exe".into() }], hours: None };
        let running = HashSet::from([processes::file_id("cs2.exe")]);
        assert!(has_reason(&game, &running, 0));
        assert!(!has_reason(&game, &HashSet::new(), 0));
        game.when.hours = Some(Hours { from: 60, until: 120 });
        assert!(has_reason(&game, &HashSet::new(), 90), "one reason is enough");
    }

    #[test]
    fn one_scene_comes_and_goes() {
        let (game, mut active) = (scene("Game"), Vec::new());
        assert_eq!(steps(&mut active, &[&game]), [Step::Apply("Game".into())]);
        active[0].before = Some(scene("before"));
        assert_eq!(steps(&mut active, &[&game]), []);
        assert_eq!(steps(&mut active, &[]), [], "it may come back in a moment");
        assert_eq!(steps(&mut active, &[&game]), []);
        assert_eq!(settle(&mut active, &[]), [Step::Restore(scene("before"))]);
        assert!(active.is_empty());
    }

    #[test]
    fn scenes_lie_on_top_of_each_other() {
        let (night, game) = (scene("Night"), scene("Game"));
        let start = || {
            vec![
                Active { scene: "Night".into(), before: Some(scene("day")), missed: 0 },
                Active { scene: "Game".into(), before: Some(scene("night")), missed: 0 },
            ]
        };
        let mut active = start();
        assert_eq!(settle(&mut active, &[&night]), [Step::Restore(scene("night"))], "the one on top goes first");
        assert_eq!(settle(&mut active, &[]), [Step::Restore(scene("day"))]);
        let mut active = start();
        assert_eq!(settle(&mut active, &[&game]), [Step::Leave("Night".into())], "the game still covers it");
        assert_eq!(settle(&mut active, &[]), [Step::Restore(scene("night"))]);
        let mut active = start();
        assert_eq!(settle(&mut active, &[]), [Step::Restore(scene("night")), Step::Restore(scene("day"))]);
    }

    #[test]
    fn what_nothing_covers_comes_back_at_once() {
        let game = scene("Game");
        let day = Scene { brightness: Some(90), ..scene("day") };
        let mut active = vec![
            Active { scene: "Night".into(), before: Some(day), missed: 0 },
            Active { scene: "Game".into(), before: Some(Scene { volume: Some(0.1), ..scene("night") }), missed: 0 },
        ];
        // The game has its own volume, but it says nothing about the brightness.
        let brightness = Scene { volume: None, brightness: Some(90), ..scene("day") };
        assert_eq!(settle(&mut active, &[&game]), [Step::Restore(brightness)]);
        assert_eq!(settle(&mut active, &[]), [Step::Restore(scene("night"))], "with the volume of the day");
    }

    #[test]
    fn nothing_comes_back_after_the_user_has_chosen() {
        let game = scene("Game");
        let mut active = vec![Active { scene: "Game".into(), before: None, missed: 0 }];
        assert_eq!(steps(&mut active, &[&game]), []);
        assert_eq!(settle(&mut active, &[]), [Step::Leave("Game".into())]);
    }
}
