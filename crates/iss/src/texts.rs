//! Which texts the game looks up: some say what it wants of the player's hands (`hand`); for test runs each is told once, so that a log says which screen is
//! open. And those that name the PS4 controller's touchpad or its sticks in words say it with the sign instead (which the port draws as the player's own key
//! or button: `signs`), unless a PlayStation controller is meant. The Paper Trail's send nobody to its website any more, which closed in 2018.

use crate::pads::{self, Hand};
use crate::{probe, say, system};
use clib::string;
use host::{at, for_game, ours};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};

pub static TELL: AtomicBool = AtomicBool::new(false);
static SEEN: Mutex<Option<HashSet<u64>>> = Mutex::new(None);

for_game! {
    /// The entry of a text: at 8 its name and, behind its end, the words.
    fn look_up(table: usize, number: u64, how: usize) -> usize {
        let e = own::look_up()(table, number, how);
        if e != 0 {
            crate::signs::note(number, || said(e).0);
        }
        if TELL.load(Relaxed) && e != 0 && SEEN.lock().unwrap().get_or_insert_default().insert(number) {
            let (name, words) = said(e);
            say!("text {name}: {}", words.replace('\n', " / "));
            // (Who asks, for finding the code behind a screen.)
            let here = 0u64;
            say!("  number {number:016x}, asked by {}", crate::report::callers(&raw const here as u64, 14).iter().map(|a| format!("{a:x}")).collect::<Vec<_>>().join(" "));
        }
        // (Another text's words, where one of ours is made of them.)
        let words = |name: &str| Some(own::look_up()(table, probe::number(name), how)).filter(|e| *e != 0).map(|e| said(e).1);
        if e == 0 { 0 } else { for_hands(number, e, words) }
    }
}
ours! {
    look_up(also): 0x535fa0, fn(usize, u64, usize) -> usize, look_up;
}

/// A text's name and its words.
fn said(entry: usize) -> (String, String) {
    // SAFETY: an entry of the game's.
    unsafe {
        let p = *((entry + 8) as *const *const u8);
        let name = string(p);
        let words = string(p.add(name.len() + 1));
        (name, words)
    }
}

/// The signs of the touchpad's button, the two sticks and R2 in the game's letters.
const PAD: &str = "\u{f098}";
const LEFT: &str = "\u{f08a}";
const RIGHT: &str = "\u{f08c}";
const SPRAY: &str = "\u{f087}";

/// The texts it is about.
const TEXTS: [&str; 22] = [
    "u_hint_aim", "u_hint_move", "u_hint_three_powers", "u_hint_two_powers", "u_hint_vor_door", "u_interact_press_for_details", "u_powerk_desc_concretedrain",
    "u_powerk_desc_concretedrain_alt", "u_powerk_desc_laserdrain", "u_powerk_desc_laserdrain_alt", "u_powerk_desc_smokedrain", "u_powerk_desc_smokedrain_alt",
    "u_powerk_desc_tvdrain", "u_powerk_desc_tvdrain_alt", "u_powerk_desc_smokeorbitaldrop", "u_powerk_desc_tvupgradesuperfloat", "u_protip_ftp_12",
    "u_trainer_smi_push_car", "u_trainer_smi_push_car_alt", "u_brief_tilt_controller", "u_stencil_sideways_controller", "u_stencil_shake_controller",
];

/// What a language calls those things.
struct Words {
    language: &'static [&'static str],
    /// The touchpad's button, a stick (the sign follows it, or it follows the sign), both thumbs: what of the game's sentence goes, and what comes there.
    /// (In their order: the longer ones first.)
    swaps: &'static [(&'static str, &'static str)],
    /// Whole sentences of our own, where the game's says what only its own controller can do. `{}` is the sign: hold it to open the door; point with it; hold it
    /// (to shake the can); and shaking the mouse.
    door: &'static str,
    point: &'static str,
    hold: &'static str,
    shake: &'static str,
}
const LANGUAGES: [Words; 14] = [
    Words {
        language: &["english", "british"],
        swaps: &[("the Touch Pad Button", PAD), ("Touch Pad Button", PAD), (" with both thumbs", ""), ("the Left Stick ", ""), ("Left Stick ", ""), ("Right Stick ", "")],
        door: "Hold {} to open the door",
        point: "Point with {}",
        hold: "Hold {}",
        shake: "Shake the mouse",
    },
    Words {
        language: &["german"],
        swaps: &[("die Touchpad-Taste", PAD), ("Touchpad-Taste", PAD), (" mit beiden Daumen", ""), ("dem rechten Stick ", ""), ("dem linken Stick ", ""), ("den linken Stick ", "")],
        door: "Halten Sie {} gedrückt, um die Tür zu öffnen.",
        point: "Mit {} zielen",
        hold: "{} gedrückt halten",
        shake: "Maus schütteln",
    },
    Words {
        language: &["french", "quebecois"],
        swaps: &[("la touche pavé tactile", PAD), (" des deux pouces", ""), ("le joystick droit ", ""), ("le joystick gauche ", "")],
        door: "Maintenez {} enfoncée pour ouvrir la porte.",
        point: "Viser avec {}",
        hold: "Maintenir {} enfoncée",
        shake: "Secouer la souris",
    },
    Words {
        language: &["spanish", "latino"],
        swaps: &[("el botón del panel táctil", PAD), (" con ambos pulgares", ""), ("el joystick derecho ", ""), ("el joystick izquierdo ", "")],
        door: "Mantén pulsado {} para abrir la puerta.",
        point: "Apunta con {}",
        hold: "Mantén pulsado {}",
        shake: "Agita el ratón",
    },
    Words {
        language: &["italian"],
        swaps: &[("il pulsante touch pad", PAD), (" con entrambi i pollici", ""), ("la levetta destra ", ""), ("la levetta sinistra ", "")],
        door: "Tieni premuto {} per aprire la porta",
        point: "Mira con {}",
        hold: "Tieni premuto {}",
        shake: "Scuoti il mouse",
    },
    Words {
        language: &["portuguese", "brazilian"],
        swaps: &[
            ("no Botão do Painel Tátil", PAD), ("o Botão do Painel Tátil", PAD), ("o botão do painel tátil", PAD), (" com os dois polegares", ""), ("o manípulo direito ", ""),
            ("o manípulo esquerdo ", ""),
        ],
        door: "Mantém premido {} para abrir a porta",
        point: "Aponta com {}",
        hold: "Mantém premido {}",
        shake: "Agita o rato",
    },
    Words {
        language: &["dutch"],
        swaps: &[("de touchpad-toets", PAD), (" met twee duimen", ""), (" met beide duimen", ""), ("de rechter joystick ", ""), ("de linker joystick ", "")],
        door: "Hou {} ingedrukt om de deur te openen.",
        point: "Richt met {}",
        hold: "Hou {} ingedrukt",
        shake: "Schud de muis",
    },
    Words {
        language: &["polish"],
        swaps: &[
            ("przycisk panelu dotykowego", PAD), (" obydwoma kciukami", ""), (" oboma kciukami", ""), ("prawego drążka ", ""), ("lewego drążka ", ""), ("lewy drążek ", ""),
        ],
        door: "Przytrzymaj {}, aby otworzyć drzwi.",
        point: "Celuj: {}",
        hold: "Przytrzymaj {}",
        shake: "Potrząśnij myszą",
    },
    Words {
        language: &["russian"],
        swaps: &[
            ("кнопку сенсорной панели", PAD), (" двумя пальцами", ""), ("правый джойстик ", ""), ("левый джойстик ", ""), ("левого джойстика ", ""),
        ],
        door: "Удерживайте {}, чтобы открыть дверь",
        point: "Наводите: {}",
        hold: "Удерживайте {}",
        shake: "Встряхните мышь",
    },
    Words {
        language: &["danish"],
        swaps: &[("touchpad-knappen", PAD), (" med begge tommelfingre", ""), ("venstre pind (\u{f08a})", LEFT)],
        door: "Hold {} nede for at åbne døren",
        point: "Sigt med {}",
        hold: "Hold {} nede",
        shake: "Ryst musen",
    },
    Words {
        language: &["norwegian"],
        swaps: &[
            ("styreplateknappen", PAD), (" med begge tomlene", ""), ("den høyre spaken ", ""), ("den venstre spaken ", ""), ("venstre spak ", ""),
        ],
        door: "Hold inne {} for å åpne døren",
        point: "Sikt med {}",
        hold: "Hold inne {}",
        shake: "Rist musen",
    },
    Words {
        language: &["swedish"],
        swaps: &[("styrplattsknappen", PAD), (" med båda tummarna", ""), ("högerspaken ", ""), ("vänsterspaken ", "")],
        door: "Håll in {} för att öppna dörren",
        point: "Sikta med {}",
        hold: "Håll in {}",
        shake: "Skaka musen",
    },
    Words {
        language: &["finnish"],
        swaps: &[
            ("kosketusalueen painiketta", PAD), ("kosketusalueen painike", PAD), (" molemmilla peukaloilla", ""), ("oikeaa sauvaa ", ""), ("vasenta sauvaa ", ""),
            ("Vasen sauva ", ""),
        ],
        door: "Avaa ovi pitämällä {} painettuna",
        point: "Tähtää: {}",
        hold: "Pidä {} painettuna",
        shake: "Ravista hiirtä",
    },
    Words {
        language: &["turkish"],
        swaps: &[
            ("iki başparmağını Dokunmatik Yüzey Düğmesine bas", "\u{f098} düğmesine bas"), ("İki başparmağınla Dokunmatik Yüzey Düğmesine", "\u{f098} düğmesine"),
            ("Dokunmatik Yüzey Düğmesine", "\u{f098} düğmesine"), ("Dokunmatik Yüzek Düğmesine", "\u{f098} düğmesine"), ("Sağ Çubuğu ", ""), ("Sol Çubuğu ", ""),
            ("\u{f08a} sol çubuk", LEFT), ("\u{f08a} sol çubuğu", LEFT),
        ],
        door: "Kapıyı açmak için {} düğmesini basılı tut",
        point: "{} ile nişan al",
        hold: "{} düğmesini basılı tut",
        shake: "Fareyi salla",
    },
];

/// What a text of those says to hands that hold something else than a PlayStation controller; none: as it is.
fn worded(name: &str, words: &str, language: &str, hands: Hand) -> Option<String> {
    if hands == Hand::PlayStation {
        return None;
    }
    let l = LANGUAGES.iter().find(|l| l.language.contains(&language))?;
    let own = match name {
        "u_hint_vor_door" => l.door.replace("{}", PAD),
        // (The port lays the controller on its side by itself: what is left to do is to point it.)
        "u_brief_tilt_controller" | "u_stencil_sideways_controller" => l.point.replace("{}", RIGHT),
        "u_stencil_shake_controller" if hands == Hand::Keys => l.shake.into(),
        "u_stencil_shake_controller" => l.hold.replace("{}", SPRAY),
        _ => l.swaps.iter().fold(words.to_string(), |w, (from, to)| w.replace(from, to)),
    };
    (own != words).then_some(own)
}

/// The Paper Trail's website (`website.rs` answers in its place). The texts that send the player there do so in a line of their own, in every language of the game. Those that end a mission
/// say instead that the next one opens by itself, the others leave the line out.
const SITE: &str = "inFAMOUSPaperTrail.com";
const NEXT: &str = "The website closed in 2018. The next mission opens by itself.";
const ENDS: [&str; 20] = [
    "u_pt1_fdd_check_status", "u_pt1_rtc_check_status", "u_pt1_tdd_check_status", "u_pt2_fdj_check_status", "u_pt2_fdl_check_status", "u_pt2_idd_check_status", "u_pt3_ccp_check_status",
    "u_pt3_das_check_status", "u_pt3_ltc_check_status", "u_pt4_fbb_check_status", "u_pt4_sbb_check_status", "u_pt4_stl_check_status", "u_pt5_dlv_check_status", "u_pt5_dlv_check_status_van",
    "u_pt5_dmv_check_status", "u_pt5_svh_check_status", "u_pt6_cho_check_status", "u_pt6_ipt_check_status", "u_pt6_slw_check_status", "u_pt_dove_check_status",
];
const OTHERS: [&str; 9] = ["u_pt1_intro_desc", "u_pt2_idd_desc", "u_pt2_sdd_desc", "u_pt3_ltc_desc", "u_pt4_sbb_desc", "u_pt5_svh_desc", "u_pt6_slw_desc", "u_pt6_fc_check_status", "u_pt_check_status"];
/// One mission had the player look for a place by a photo that was only on the website, and says nothing else about it: these two say in the game's own words what is looked for and in which
/// district (body bags at three spots of it; near them the game shows a circle on the map).
const PHOTO: [&str; 2] = ["u_pt4_fbb_find_crime_brief", "u_pt4_fbb_desc"];
const PHOTOS: [&str; 2] = ["u_pt4_fbb_find_crime_note", "u_district_5_name"];
/// What such a text says without the website; none: it doesn't name it. (Behind a text's last line stands a sign of the game's, \u{f005}: it stays.)
fn without_site(words: &str, next: Option<&str>) -> Option<String> {
    let mut lines: Vec<&str> = words.split('\n').collect();
    let at = lines.iter().position(|l| l.contains(SITE)).filter(|_| lines.len() > 1)?;
    let end = if lines[at].ends_with('\u{f005}') { "\u{f005}" } else { "" };
    match next {
        Some(n) => lines[at] = n,
        None => drop(lines.remove(at)),
    }
    Some(lines.join("\n") + end)
}

/// An entry of our own in the place of one of the game's: its 0x20 bytes, but for the words.
struct Ours {
    /// Where the game's text lay, and what it said.
    from: (usize, String),
    entry: &'static mut [usize; 4],
}
/// What the texts are about that get other words here.
#[derive(Clone, Copy, PartialEq)]
enum About {
    Hands,
    Site { next: bool },
    Photo,
}
/// The entry of a text for what the player has in hand and what there is today: the game's, or ours.
fn for_hands(number: u64, e: usize, other: impl Fn(&str) -> Option<String>) -> usize {
    static ABOUT: OnceLock<HashMap<u64, About>> = OnceLock::new();
    static OURS: Mutex<Option<HashMap<(u64, u8), Option<Ours>>>> = Mutex::new(None);
    let about = ABOUT.get_or_init(|| {
        let of = |l: &[&str], a: About| l.iter().map(|t| (probe::number(t), a)).collect::<Vec<_>>();
        [of(&TEXTS, About::Hands), of(&ENDS, About::Site { next: true }), of(&OTHERS, About::Site { next: false }), of(&PHOTO, About::Photo)].concat().into_iter().collect()
    });
    let Some(&about) = about.get(&number) else { return e };
    let hands = if about == About::Hands { pads::shown() } else { Hand::PlayStation };
    if about == About::Hands && hands == Hand::PlayStation {
        return e;
    }
    // SAFETY: an entry of the game's, 0x20 bytes long; the number of the language its texts are in now.
    let (theirs, language) = unsafe { (*(e as *const [usize; 4]), *(at(0xe17178) as *const i32)) };
    let (name, words) = said(e);
    let mut all = OURS.lock().unwrap();
    let mine = all.get_or_insert_default().entry((number, hands as u8)).or_default();
    if mine.as_ref().is_none_or(|m| m.from.0 != theirs[1] || m.from.1 != words) {
        let own = match about {
            About::Hands => usize::try_from(language).ok().and_then(|l| system::LANGUAGES.get(l)).and_then(|l| worded(&name, &words, l, hands)),
            About::Site { next } => without_site(&words, next.then(|| config::texts::say(NEXT))),
            About::Photo => other(PHOTOS[0]).zip(other(PHOTOS[1])).map(|(what, district)| format!("{}\n{district}", what.trim_end_matches('.'))),
        };
        let Some(own) = own else { return e };
        // (For good: the game may hold on to it. There are few of them, and each is made once in a run.)
        let text = Box::leak(format!("{name}\0{own}\0").into_boxed_str()).as_ptr() as usize;
        *mine = Some(Ours { from: (theirs[1], words), entry: Box::leak(Box::new([theirs[0], text, theirs[2], theirs[3]])) });
    }
    let Some(m) = mine else { return e };
    // (Which package it is in stands behind the words' place, and may be another one now.)
    [m.entry[0], m.entry[2], m.entry[3]] = [theirs[0], theirs[2], theirs[3]];
    m.entry.as_ptr() as usize
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nobody_is_sent_to_the_website() {
        let words = "Photos added to your profile.\nLog in to \u{f003}inFAMOUSPaperTrail.com\u{f003} to examine them.\u{f005}";
        assert_eq!(without_site(words, Some("It is gone.")).unwrap(), "Photos added to your profile.\nIt is gone.\u{f005}");
        assert_eq!(without_site(words, None).unwrap(), "Photos added to your profile.\u{f005}");
        assert_eq!(without_site("Send Evidence", Some("It is gone.")), None);
        // (Where the text is nothing but that line there is nothing to put it into.)
        assert_eq!(without_site("See inFAMOUSPaperTrail.com", None), None);
    }
    #[test]
    fn the_players_keys_stand_where_the_touchpad_was_named() {
        let words = "Press and hold the Touch Pad Button with both thumbs to drain Concrete Sources.";
        let said = |hands| worded("u_powerk_desc_concretedrain_alt", words, "english", hands);
        assert_eq!(said(Hand::Keys).unwrap(), "Press and hold \u{f098} to drain Concrete Sources.");
        assert_eq!(said(Hand::Xbox), said(Hand::Keys));
        assert_eq!(said(Hand::PlayStation), None);
        // A stick's name goes, its sign stays.
        assert_eq!(worded("u_hint_move", "Bewegen Sie sich mit dem linken Stick \u{f08a}.", "german", Hand::Keys).unwrap(), "Bewegen Sie sich mit \u{f08a}.");
        // Every language of the game's texts is there once, with a sign in every sentence that needs one.
        for l in &LANGUAGES {
            assert!([l.door, l.point, l.hold].iter().all(|s| s.matches("{}").count() == 1) && !l.shake.contains("{}"), "{:?}", l.language);
            assert!(l.language.iter().all(|n| system::LANGUAGES.contains(n)));
        }
        // What isn't about hands, or in a language without words here, stays as it is.
        assert_eq!(worded("u_hint_aim", "\u{f08c} de miru", "japanese", Hand::Keys), None);
    }
}
