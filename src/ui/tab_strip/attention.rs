use eframe::egui;
use std::time::Duration;

const FLASH_SECONDS: f64 = 2.5;
const BELL_SECONDS: f64 = 5.0;
const FADE_SECONDS: f64 = 0.75;
const FRAME: Duration = Duration::from_millis(16);

#[derive(Clone, Copy, Debug, Default)]
enum Bell {
    #[default]
    Hidden,
    Unread,
    Seen(f64),
}

#[derive(Default)]
pub(in crate::ui) struct Attention {
    flash: Option<f64>,
    bell: Bell,
}

#[derive(Clone, Copy, Default)]
pub(in crate::ui) struct Indicator {
    pub flash: f32,
    pub bell: f32,
}

impl Attention {
    pub(in crate::ui) fn changed(&mut self, now: f64, visible: bool) {
        self.flash = Some(now);
        self.bell = if visible {
            Bell::Seen(now)
        } else {
            Bell::Unread
        };
    }

    pub(in crate::ui) fn selected(&mut self) {
        self.bell = Bell::Hidden;
    }

    pub(in crate::ui) fn update(&mut self, ctx: &egui::Context, now: f64, visible: bool) {
        if visible && matches!(self.bell, Bell::Unread) {
            self.bell = Bell::Seen(now);
        }
        if let Some(start) = self.flash {
            if now - start < FLASH_SECONDS {
                ctx.request_repaint_after(FRAME);
            } else {
                self.flash = None;
            }
        }
        if let Bell::Seen(start) = self.bell {
            let fade_at = start + BELL_SECONDS;
            if now < fade_at {
                ctx.request_repaint_after(Duration::from_secs_f64(fade_at - now));
            } else if now < fade_at + FADE_SECONDS {
                ctx.request_repaint_after(FRAME);
            } else {
                self.bell = Bell::Hidden;
            }
        }
    }

    pub(in crate::ui) fn indicator(&self, now: f64) -> Indicator {
        let flash = self.flash.map_or(0.0, |start| {
            let t = ((now - start) / FLASH_SECONDS).clamp(0.0, 1.0) as f32;
            let pulse = 1.0 - (2.0 * t - 1.0).abs();
            pulse * pulse * (3.0 - 2.0 * pulse)
        });
        let bell = match self.bell {
            Bell::Hidden => 0.0,
            Bell::Unread => 1.0,
            Bell::Seen(start) => {
                (1.0 - (now - start - BELL_SECONDS) / FADE_SECONDS).clamp(0.0, 1.0) as f32
            }
        };
        Indicator { flash, bell }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pulse_returns_to_normal_and_background_bell_waits_for_selection() {
        let mut attention = Attention::default();
        attention.changed(10.0, false);
        assert_eq!(attention.indicator(10.0).flash, 0.0);
        assert_eq!(attention.indicator(11.25).flash, 1.0);
        assert_eq!(attention.indicator(12.5).flash, 0.0);
        assert_eq!(attention.indicator(100.0).bell, 1.0);
        attention.selected();
        assert_eq!(attention.indicator(100.0).bell, 0.0);
    }

    #[test]
    fn focused_bell_fades_after_five_seconds() {
        let mut attention = Attention::default();
        attention.changed(0.0, true);
        assert_eq!(attention.indicator(5.0).bell, 1.0);
        assert_eq!(attention.indicator(5.375).bell, 0.5);
        assert_eq!(attention.indicator(5.75).bell, 0.0);
    }
}
