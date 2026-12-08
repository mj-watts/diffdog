use super::Action;
use eframe::egui::{Key, Modifiers};

pub(super) fn shortcut(
    key: Key,
    modifiers: Modifiers,
    active: usize,
    focused_tab: Option<usize>,
    count: usize,
) -> Option<Action> {
    const NUMBERS: [Key; 9] = [
        Key::Num1,
        Key::Num2,
        Key::Num3,
        Key::Num4,
        Key::Num5,
        Key::Num6,
        Key::Num7,
        Key::Num8,
        Key::Num9,
    ];
    if modifiers.matches_exact(Modifiers::COMMAND) {
        return match key {
            Key::O => Some(Action::Open),
            Key::F => Some(Action::FindFiles),
            Key::T => Some(Action::NewTab),
            Key::W => Some(Action::Close(active)),
            _ => NUMBERS
                .iter()
                .position(|&digit| digit == key)
                .map(Action::Select),
        };
    }
    if key == Key::Tab && modifiers.ctrl && !modifiers.alt && !modifiers.mac_cmd {
        return Some(Action::Cycle(if modifiers.shift { -1 } else { 1 }));
    }
    if let Some(index) = focused_tab.filter(|&index| index < count)
        && modifiers.is_none()
    {
        return match key {
            Key::ArrowLeft => Some(Action::Select((index + count - 1) % count)),
            Key::ArrowRight => Some(Action::Select((index + 1) % count)),
            Key::Home => Some(Action::First),
            Key::End => Some(Action::Last),
            _ => None,
        };
    }
    None
}
