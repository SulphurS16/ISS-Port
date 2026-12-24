//! What the player can do in the game, with what each control is called and the keys and buttons it comes with.

/// What a hand does in the game: a button of the PS4's controller, or a way of its left stick (right and down are more).
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Does {
    Button(u32),
    Stick(i8, i8),
}
/// A control: its name in the settings (`keys.<name>`, `controller.<name>`), what the player reads, what it does, and the keys and the controller's
/// buttons it comes with (`keys`: how they are written). The keys lie as in most PC games of this kind.
pub struct Control {
    pub name: &'static str,
    pub label: &'static str,
    /// What it is good for.
    pub help: &'static str,
    pub does: Does,
    pub keys: &'static str,
    pub pad: &'static str,
}
const fn control(name: &'static str, label: &'static str, help: &'static str, does: Does, keys: &'static str, pad: &'static str) -> Control {
    Control { name, label, help, does, keys, pad }
}
/// (The game's own words for them, `u_controls_...` in its texts; the keys lie as in most PC games of this kind.)
pub static CONTROLS: [Control; 20] = [
    control("move_forward", "Move forward", "Walking, running and climbing.", Does::Stick(0, -1), "W", ""),
    control("move_back", "Move back", "Walking, running and climbing.", Does::Stick(0, 1), "S", ""),
    control("move_left", "Move left", "Walking, running and climbing.", Does::Stick(-1, 0), "A", ""),
    control("move_right", "Move right", "Walking, running and climbing.", Does::Stick(1, 0), "D", ""),
    control("main_attack", "Main attack", "Shoots what is aimed at.", Does::Button(0x200), "Mouse1", "RT"),
    control("zoom", "Zoom", "Aims closer, for as long as it is held.", Does::Button(0x100), "Mouse2", "LT"),
    control("heavy_attack", "Heavy attack", "The strong shot.", Does::Button(0x800), "R, Mouse3", "RB"),
    control("special_power", "Special power", "The grenade and the like, by the power Delsin has.", Does::Button(0x400), "Q", "LB"),
    control("jump", "Jump", "Held in the air, he glides.", Does::Button(0x4000), "Space", "A"),
    control("dash", "Dash", "A dash through the air, over the ground, through vents and fences.", Does::Button(0x2000), "Shift", "B"),
    control("melee", "Melee", "Strikes who is near.", Does::Button(0x8000), "F", "X"),
    control("karmic_actions", "Karmic actions", "Subdues or executes enemies who can't fight any more.", Does::Button(0x1000), "T", "Y"),
    control("interact", "Interact", "Drains smoke, neon and the like, opens and lifts: whatever the game asks for on the touchpad.", Does::Button(0x10_0000), "E", "Back, Touchpad"),
    control("karmic_attack", "Karmic attack", "The strongest power, once it is charged. On a controller: down on the directional buttons.", Does::Button(0x40), "X, Down", "Down"),
    control("ping", "Where to go", "Shows the way to the next task. On a controller: the right stick pressed.", Does::Button(0x4), "Tab", "RS"),
    control("pause", "Pause menu", "The map, the powers and the options.", Does::Button(0x8), "Escape", "Start"),
    control("up", "Directional button up", "Where the game asks for it.", Does::Button(0x10), "Up", "Up"),
    control("left", "Directional button left", "Where the game asks for it.", Does::Button(0x80), "Left", "Left"),
    control("right", "Directional button right", "Where the game asks for it.", Does::Button(0x20), "Right", "Right"),
    control("left_stick", "Left stick pressed", "Where the game asks for it.", Does::Button(0x2), "C", "LS"),
];
