//! Sliders whose value the mouse wheel steps: a notch moves it by a twentieth of its range
//! (5%), a two-hundredth with Ctrl (Cmd on macOS); a logarithmic one by 25% of its value,
//! 2.5% with Ctrl. Never by less than the last decimal shown, nor less than 1 for an
//! integer. The panel under the slider doesn't scroll meanwhile. Up raises values, down
//! lowers them, unless Preferences reverses it (see [set_reversed]). Angles' fields and dials
//! step by 5°, 1° with Ctrl (see [angle_wheel]).

use std::ops::RangeInclusive;

use egui::emath::Numeric;
use egui::{Event, Id, MouseWheelUnit, Response, Slider, Ui, Vec2};

/// Where the wheel's direction is kept, with the app's preferences and in the context.
pub const REVERSED_KEY: &str = "reverse_wheel_on_values";

/// The wheel down raises values and up lowers them (Preferences), rather than the
/// reverse.
pub fn set_reversed(ctx: &egui::Context, reversed: bool) {
    ctx.data_mut(|d| d.insert_temp(Id::unique(REVERSED_KEY), reversed));
}

fn reversed(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp(Id::unique(REVERSED_KEY)))
        .unwrap_or(false)
}

/// A slider of `value` in `range`, with `decimals` shown (all when `None`).
pub fn add<N: Numeric>(
    ui: &mut Ui,
    value: &mut N,
    range: RangeInclusive<N>,
    decimals: Option<usize>,
) -> Response {
    add_with(ui, value, range, decimals, false, |s| s)
}

/// [add], logarithmic when `log`, the slider changed by `style` (its formatter, ...).
pub fn add_with<N: Numeric>(
    ui: &mut Ui,
    value: &mut N,
    range: RangeInclusive<N>,
    decimals: Option<usize>,
    log: bool,
    style: impl FnOnce(Slider<'_>) -> Slider<'_>,
) -> Response {
    let mut slider = Slider::new(value, range.clone()).logarithmic(log);
    if let Some(d) = decimals {
        slider = slider.fixed_decimals(d);
    }
    let mut r = ui.add(style(slider));
    wheel(&mut r, value, range, decimals, log);
    r
}

/// Steps `value` by the wheel turned over the slider `r`.
fn wheel<N: Numeric>(
    r: &mut Response,
    value: &mut N,
    range: RangeInclusive<N>,
    decimals: Option<usize>,
    log: bool,
) {
    let Some((notches, fine)) = notches(r) else {
        return;
    };
    let (lo, hi) = (range.start().to_f64(), range.end().to_f64());
    let span = hi - lo;
    let v = value.to_f64();
    let least = if N::INTEGRAL {
        1.0
    } else {
        decimals.map_or(0.0, |d| 10f64.powi(-(d as i32)))
    };
    let n = f64::from(notches);
    // A ratio only steps values of one sign: a range below zero steps linearly.
    let mut next = if log && lo >= 0.0 {
        let ratio: f64 = if fine { 1.025 } else { 1.25 };
        let scaled = v * ratio.powf(n);
        // Near zero a ratio barely moves: up from there by a step at least, down to
        // the start of the range under it.
        let floor = (span / 1000.0).max(least);
        if n > 0.0 {
            scaled.max(v + least).max(floor)
        } else if scaled < floor {
            lo
        } else {
            scaled.min(v - least)
        }
    } else {
        let step = (span / if fine { 200.0 } else { 20.0 }).max(least);
        let step = if N::INTEGRAL {
            step.round().max(1.0)
        } else {
            step
        };
        v + n * step
    };
    if let Some(d) = decimals.filter(|_| !N::INTEGRAL) {
        let k = 10f64.powi(d as i32);
        next = (next * k).round() / k;
    }
    if N::INTEGRAL {
        next = next.round();
    }
    let next = next.clamp(lo.min(hi), hi.max(lo));
    if next != v {
        *value = N::from_f64(next);
        r.mark_changed();
    }
}

/// Steps the angle `deg` by the wheel turned over `r` (an angle's field or dial): to the
/// next multiple of 5° a notch, of 1° with Ctrl, then `fit` keeps it within its range
/// (wrapping it or clamping it). Returns true, and marks `r` changed, only if it changed.
pub fn angle_wheel(r: &mut Response, deg: &mut f32, fit: impl FnOnce(f32) -> f32) -> bool {
    let Some((notches, fine)) = notches(r) else {
        return false;
    };
    let step = if fine { 1.0 } else { 5.0 };
    // From a whole step: the first notch goes to the next one, not a step further.
    let from = if notches > 0.0 {
        (*deg / step).floor()
    } else {
        (*deg / step).ceil()
    };
    let next = fit((from + notches) * step);
    if next == *deg {
        return false;
    }
    *deg = next;
    r.mark_changed();
    true
}

/// The whole notches the wheel turned over `r` this frame, a trackpad's points counted as
/// a wheel's (the rest kept for later), and whether Ctrl (Cmd on macOS) was held. While
/// the pointer is over `r`, the wheel is its own: the panel under it doesn't scroll.
fn notches(r: &Response) -> Option<(f32, bool)> {
    if !r.hovered() || !r.enabled() {
        return None;
    }
    let id = r.id.with("wheel");
    let (turned, fine) = r.ctx.input_mut(|i| {
        let mut n = 0.0;
        let mut fine = false;
        for e in &i.events {
            if let Event::MouseWheel {
                unit,
                delta,
                modifiers,
                ..
            } = e
            {
                let d = delta.y + delta.x;
                n += match unit {
                    MouseWheelUnit::Point => d / 50.0,
                    MouseWheelUnit::Line => d,
                    MouseWheelUnit::Page => d * 5.0,
                };
                fine |= modifiers.command || modifiers.ctrl;
            }
        }
        // The wheel is the widget's: the panel doesn't scroll.
        i.smooth_scroll_delta = Vec2::ZERO;
        (n, fine)
    });
    if turned == 0.0 {
        return None;
    }
    let turned = if reversed(&r.ctx) { -turned } else { turned };
    let total = turned + r.ctx.data(|d| d.get_temp::<f32>(id)).unwrap_or(0.0);
    let notches = total.trunc();
    r.ctx.data_mut(|d| d.insert_temp(id, total - notches));
    (notches != 0.0).then_some((notches, fine))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Shows a slider of `v` in `range`, the wheel turned `notches` over it (with Ctrl
    /// when `fine`), and returns whether it changed.
    fn turn<N: Numeric>(
        v: &mut N,
        range: RangeInclusive<N>,
        decimals: Option<usize>,
        log: bool,
        notches: f32,
        fine: bool,
    ) -> bool {
        turn_in(
            &egui::Context::default(),
            v,
            range,
            decimals,
            log,
            notches,
            fine,
        )
    }

    fn turn_in<N: Numeric>(
        ctx: &egui::Context,
        v: &mut N,
        range: RangeInclusive<N>,
        decimals: Option<usize>,
        log: bool,
        notches: f32,
        fine: bool,
    ) -> bool {
        let start = ctx.input(|i| i.time) + 0.1;
        let mut changed = false;
        let mut at = egui::Pos2::ZERO;
        for k in 0..3 {
            let mut events = vec![Event::PointerMoved(at)];
            if k == 2 {
                let modifiers = if fine {
                    egui::Modifiers::COMMAND
                } else {
                    egui::Modifiers::NONE
                };
                events.push(Event::MouseWheel {
                    unit: MouseWheelUnit::Line,
                    delta: egui::vec2(0.0, notches),
                    modifiers,
                    phase: egui::TouchPhase::Move,
                    source: egui::MouseWheelSource::Wheel,
                });
            }
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(400.0, 200.0),
                )),
                time: Some(start + f64::from(k) * 0.1),
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                let r = add_with(ui, v, range.clone(), decimals, log, |s| s);
                at = r.rect.left_center() + egui::vec2(20.0, 0.0);
                changed = r.changed();
            });
            out.textures_delta.clear();
        }
        changed
    }

    #[test]
    fn the_wheel_steps_the_value_finer_with_ctrl() {
        let mut v = 0.5f32;
        assert!(turn(&mut v, 0.0..=1.0, Some(2), false, 1.0, false));
        assert!((v - 0.55).abs() < 1e-6, "{v}");
        turn(&mut v, 0.0..=1.0, Some(2), false, -2.0, false);
        assert!((v - 0.45).abs() < 1e-6, "{v}");
        // A two-hundredth is 0.005: no finer than the 0.01 shown.
        turn(&mut v, 0.0..=1.0, Some(2), false, 1.0, true);
        assert!((v - 0.46).abs() < 1e-6, "{v}");
        let mut p = 50.0f32;
        turn(&mut p, 0.0..=100.0, Some(1), false, 1.0, true);
        assert!((p - 50.5).abs() < 1e-4, "{p}");
        // Within the range.
        let mut v = 0.98f32;
        turn(&mut v, 0.0..=1.0, Some(2), false, 3.0, false);
        assert_eq!(v, 1.0);
    }

    /// A dial at `deg`, the wheel turned `notches` over it (with Ctrl when `fine`): the
    /// angle it sets.
    fn turn_dial(mut deg: f32, notches: f32, fine: bool) -> f32 {
        let ctx = egui::Context::default();
        let mut at = egui::Pos2::ZERO;
        for k in 0..3 {
            let mut events = vec![Event::PointerMoved(at)];
            if k == 2 {
                let modifiers = if fine {
                    egui::Modifiers::COMMAND
                } else {
                    egui::Modifiers::NONE
                };
                events.push(Event::MouseWheel {
                    unit: MouseWheelUnit::Line,
                    delta: egui::vec2(0.0, notches),
                    modifiers,
                    phase: egui::TouchPhase::Move,
                    source: egui::MouseWheelSource::Wheel,
                });
            }
            let input = egui::RawInput {
                time: Some(f64::from(k) * 0.1),
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                let r =
                    crate::ui::dial::angle_dial(ui, &mut deg, crate::ui::dial::Turn::FromTop, 0.0);
                at = r.rect.center();
            });
            out.textures_delta.clear();
        }
        deg
    }

    #[test]
    fn the_wheel_turns_a_dial_to_the_next_step() {
        assert_eq!(turn_dial(12.3, 1.0, false), 15.0, "to the next 5°");
        assert_eq!(turn_dial(12.3, -1.0, false), 10.0);
        assert_eq!(turn_dial(10.0, 2.0, false), 20.0);
        assert_eq!(turn_dial(12.3, 1.0, true), 13.0, "1° with Ctrl");
        assert_eq!(turn_dial(-12.3, -1.0, true), -13.0);
        assert_eq!(turn_dial(-175.0, -2.0, false), 175.0, "around past -180°");
    }

    #[test]
    fn preferences_can_reverse_the_wheel() {
        let ctx = egui::Context::default();
        set_reversed(&ctx, true);
        let mut v = 0.5f32;
        turn_in(&ctx, &mut v, 0.0..=1.0, Some(2), false, 1.0, false);
        assert!((v - 0.45).abs() < 1e-6, "up lowers it: {v}");
        set_reversed(&ctx, false);
        turn_in(&ctx, &mut v, 0.0..=1.0, Some(2), false, 1.0, false);
        assert!((v - 0.5).abs() < 1e-6, "{v}");
    }

    #[test]
    fn integers_step_by_one_at_least() {
        let mut n = 50i32;
        turn(&mut n, 0..=100, None, false, 1.0, false);
        assert_eq!(n, 55);
        turn(&mut n, 0..=100, None, false, 1.0, true);
        assert_eq!(n, 56);
        let mut levels = 4i32;
        turn(&mut levels, 2..=10, None, false, -1.0, false);
        assert_eq!(levels, 3);
    }

    #[test]
    fn a_logarithmic_slider_steps_by_a_ratio() {
        let mut r = 4.0f32;
        turn(&mut r, 0.0..=200.0, Some(1), true, 1.0, false);
        assert!((r - 5.0).abs() < 1e-4, "{r}");
        turn(&mut r, 0.0..=200.0, Some(1), true, -1.0, false);
        assert!((r - 4.0).abs() < 1e-4, "{r}");
        let mut zero = 0.0f32;
        turn(&mut zero, 0.0..=200.0, Some(1), true, 1.0, false);
        assert!(zero > 0.0, "up from zero");
        // Below zero: steps, no jump to the other sign or to the end.
        let mut neg = -10.0f32;
        turn(&mut neg, -100.0..=100.0, Some(1), true, 1.0, false);
        assert!((neg - 0.0).abs() < 1e-4, "{neg}");
        turn(&mut neg, -100.0..=100.0, Some(1), true, -1.0, false);
        assert!((neg + 10.0).abs() < 1e-4, "{neg}");
    }

    #[test]
    fn the_wheel_at_a_range_edge_changes_nothing() {
        let ctx = egui::Context::default();
        let mut deg = 180.0f32;
        let mut changed = false;
        let mut at = egui::Pos2::ZERO;
        for k in 0..3 {
            let mut events = vec![Event::PointerMoved(at)];
            if k == 2 {
                events.push(Event::MouseWheel {
                    unit: MouseWheelUnit::Line,
                    delta: egui::vec2(0.0, 1.0),
                    modifiers: egui::Modifiers::NONE,
                    phase: egui::TouchPhase::Move,
                    source: egui::MouseWheelSource::Wheel,
                });
            }
            let input = egui::RawInput {
                time: Some(f64::from(k) * 0.1),
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                let mut r = ui.add(egui::DragValue::new(&mut deg));
                changed = angle_wheel(&mut r, &mut deg, |d| d.clamp(-180.0, 180.0));
                changed |= r.changed();
                at = r.rect.center();
            });
            out.textures_delta.clear();
        }
        assert_eq!(deg, 180.0);
        assert!(!changed);
    }
}
