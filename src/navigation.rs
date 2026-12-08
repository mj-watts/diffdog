use eframe::egui;
use egui::{Key, Modifiers};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Target {
    #[default]
    Open,
    Reference,
    Current,
    WorkingTree,
    Commit(usize),
    Files,
    File(usize),
    Diff,
}

/// The visible pane that contains a keyboard target.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pane {
    Toolbar,
    History,
    Files,
    Diff,
}

impl Target {
    pub fn pane(self) -> Pane {
        match self {
            Self::Open => Pane::Toolbar,
            Self::Reference | Self::Current | Self::WorkingTree | Self::Commit(_) => Pane::History,
            Self::Files | Self::File(_) => Pane::Files,
            Self::Diff => Pane::Diff,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Up,
    Down,
    Left,
    Right,
}

impl Direction {
    pub fn from_key(key: Key) -> Option<Self> {
        match key {
            Key::ArrowUp => Some(Self::Up),
            Key::ArrowDown => Some(Self::Down),
            Key::ArrowLeft => Some(Self::Left),
            Key::ArrowRight => Some(Self::Right),
            _ => None,
        }
    }

    pub fn consume(input: &mut egui::InputState) -> Option<Self> {
        [
            (Key::ArrowUp, Self::Up),
            (Key::ArrowDown, Self::Down),
            (Key::ArrowLeft, Self::Left),
            (Key::ArrowRight, Self::Right),
        ]
        .into_iter()
        .find_map(|(key, direction)| input.consume_key(Modifiers::NONE, key).then_some(direction))
    }
}

pub fn activate(input: &mut egui::InputState) -> bool {
    let enter = input.consume_key(Modifiers::NONE, Key::Enter);
    let space = input.consume_key(Modifiers::NONE, Key::Space);
    enter || space
}

pub struct Routes<'a> {
    pub commits: usize,
    pub working_tree: bool,
    pub working_selected: bool,
    pub current_selected: bool,
    pub current_commit: Option<usize>,
    pub files: &'a [usize],
    pub current_file: Option<usize>,
}

impl Routes<'_> {
    pub fn step(&self, focus: Target, direction: Direction) -> Target {
        use Direction::*;
        use Target::*;
        let first_commit = if self.commits != 0 {
            Commit(0)
        } else {
            Reference
        };
        let selected_commit = if self.current_selected {
            Current
        } else if self.working_selected {
            WorkingTree
        } else {
            self.current_commit.map(Commit).unwrap_or(first_commit)
        };
        let first_file = self.files.first().copied().map(File).unwrap_or(Files);
        let selected_file = self.current_file.filter(|index| self.files.contains(index));
        match (focus, direction) {
            (Commit(0), Up) if self.working_tree => WorkingTree,
            (WorkingTree, Up) if self.working_tree => Current,
            (Open, Down) | (Current, Up) | (WorkingTree, Up) | (Commit(0), Up) | (Files, Up) => {
                Reference
            }
            (Reference, Up) => Open,
            (Reference, Down) if self.working_tree => Current,
            (Current, Down) => WorkingTree,
            (Reference | WorkingTree, Down) if self.commits != 0 => first_commit,
            (Commit(i), Up) => Commit(i - 1),
            (Commit(i), Down) if i + 1 < self.commits => Commit(i + 1),
            (Commit(_) | Current | WorkingTree | Reference, Right)
                if self.current_commit.is_some()
                    || self.working_selected
                    || self.current_selected =>
            {
                selected_file.map(File).unwrap_or(first_file)
            }
            (Files | File(_), Left) => selected_commit,
            (Files, Down) => first_file,
            (File(index), Up | Down) => {
                let Some(row) = self.files.iter().position(|&i| i == index) else {
                    return first_file;
                };
                if direction == Up && row == 0 {
                    if self.current_selected {
                        Current
                    } else if self.working_selected {
                        WorkingTree
                    } else {
                        Reference
                    }
                } else if direction == Up {
                    File(self.files[row - 1])
                } else {
                    self.files.get(row + 1).copied().map(File).unwrap_or(focus)
                }
            }
            (Files | File(_), Right) if self.current_file.is_some() => Diff,
            (Diff, Left) => selected_file.map(File).unwrap_or(first_file),
            _ => focus,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Direction::*, Target::*, *};

    #[test]
    fn follows_panel_order_and_skips_directories() {
        let routes = Routes {
            commits: 3,
            working_tree: false,
            working_selected: false,
            current_selected: false,
            current_commit: Some(1),
            files: &[2, 0, 3],
            current_file: Some(0),
        };
        for (from, arrow, to) in [
            (Open, Down, Reference),
            (Reference, Down, Commit(0)),
            (Commit(0), Down, Commit(1)),
            (Commit(0), Up, Reference),
            (Commit(1), Right, File(0)),
            (Files, Down, File(2)),
            (File(2), Down, File(0)),
            (File(2), Up, Reference),
            (Reference, Up, Open),
            (File(3), Left, Commit(1)),
            (File(0), Right, Diff),
            (Diff, Up, Diff),
            (Diff, Down, Diff),
            (Diff, Left, File(0)),
        ] {
            assert_eq!(routes.step(from, arrow), to);
        }
    }

    #[test]
    fn entering_the_file_pane_skips_a_hidden_selection() {
        let routes = Routes {
            commits: 1,
            working_tree: false,
            working_selected: false,
            current_selected: false,
            current_commit: Some(0),
            files: &[2, 3],
            current_file: Some(0),
        };
        assert_eq!(routes.step(Commit(0), Right), File(2));
        assert_eq!(routes.step(Diff, Left), File(2));
    }

    #[test]
    fn working_tree_sits_between_reference_and_commits() {
        let mut routes = Routes {
            commits: 1,
            working_tree: true,
            working_selected: true,
            current_selected: false,
            current_commit: None,
            files: &[],
            current_file: None,
        };
        assert_eq!(routes.step(Reference, Down), Current);
        assert_eq!(routes.step(Current, Down), WorkingTree);
        assert_eq!(routes.step(WorkingTree, Down), Commit(0));
        assert_eq!(routes.step(Commit(0), Up), WorkingTree);
        assert_eq!(routes.step(WorkingTree, Up), Current);
        assert_eq!(routes.step(Current, Up), Reference);
        assert_eq!(routes.step(WorkingTree, Right), Files);
        assert_eq!(routes.step(Files, Left), WorkingTree);
        routes.commits = 0;
        assert_eq!(routes.step(WorkingTree, Down), WorkingTree);
    }

    #[test]
    fn empty_panes_do_not_create_invalid_focus_targets() {
        let routes = Routes {
            commits: 0,
            working_tree: false,
            working_selected: false,
            current_selected: false,
            current_commit: None,
            files: &[],
            current_file: None,
        };
        assert_eq!(routes.step(Reference, Down), Reference);
        assert_eq!(routes.step(Files, Down), Files);
        assert_eq!(routes.step(Files, Right), Files);
    }
}
