//! Moving the controller's focus inside menus, windows and the sidebar pages.
//!
//! egui's own arrow keys look at every widget on screen, so they leave an open menu for the page behind
//! it, land on window frames and resize handles, and stay stuck in text fields. Here the choice is made
//! from the widgets of the layer on top only. The library keeps egui's arrows.

use eframe::egui::{self, Id, LayerId, Order, Rect};
use crate::pad::Dir;

#[derive(Clone, Copy, Debug)]
pub(super) struct Target {
    pub id: Id,
    pub rect: Rect,
    /// Dragged but not clicked: a slider, which takes Left / Right for itself.
    pub slider: bool,
}

/// Height of a window's title bar plus its padding: nothing the user cares about sits above this.
const TITLE_STRIP: f32 = 36.0;

/// Parts of a window frame that are not controls. `area_top` is the top of the window the widget is in.
/// A slider is dragged but not clicked too, so only thin edges, corners and big drag areas count.
pub(super) fn junk(id: Id, layer: LayerId, rect: Rect, sense: egui::Sense, area_top: Option<f32>) -> bool {
    let drag_only = sense.senses_drag() && !sense.senses_click();
    let frame = drag_only
        && (id == layer.id.with("move") || rect.width() <= 10.5 || rect.height() <= 10.5 || rect.height() > 60.0 || (rect.width() == 20.0 && rect.height() == 20.0));
    // The title bar, its close / collapse buttons and the click-to-front area of an unmovable window.
    let title = layer.order == Order::Middle && area_top.is_some_and(|top| (0.0..TITLE_STRIP).contains(&(rect.min.y - top)));
    frame || title || id == Id::new("morpheus-drag")
}

/// The layers the controller stays in. None: leave it to egui.
pub(super) fn scope(ctx: &egui::Context, popup: bool, window: bool, page: bool) -> Option<Vec<LayerId>> {
    let drawn: Vec<LayerId> = ctx.viewport(|v| v.prev_pass.widgets.layer_ids().collect());
    if popup {
        // A menu and its submenus are separate layers.
        return Some(drawn.into_iter().filter(|l| l.order == Order::Foreground).collect());
    }
    if window {
        let back_to_front: Vec<LayerId> = ctx.memory(|m| m.layer_ids().collect());
        let top = back_to_front.into_iter().rev().find(|l| matches!(l.order, Order::Middle | Order::Foreground) && drawn.contains(l) && !targets(ctx, &[*l]).is_empty());
        return top.map(|l| vec![l]);
    }
    page.then(|| drawn.into_iter().filter(|l| l.order == Order::Background).collect())
}

/// A switch at the far end of a row is steered to as the whole row: otherwise Up / Down see it as far off
/// to the side and jump past it to whatever is in line (section headers, buttons at the left).
pub(super) fn set_row(ctx: &egui::Context, id: Id, row: Rect) {
    ctx.data_mut(|d| d.insert_temp(id.with("pad-row"), row));
}

/// What can be focused in `layers`, top to bottom and left to right.
pub(super) fn targets(ctx: &egui::Context, layers: &[LayerId]) -> Vec<Target> {
    // Read before the viewport lock below: both live behind the same context lock.
    let tops: Vec<Option<f32>> = layers.iter().map(|l| ctx.memory(|m| m.area_rect(l.id)).map(|r| r.top())).collect();
    let real: Vec<Target> = ctx.viewport(|v| {
        layers
            .iter()
            .zip(&tops)
            // (without the background of a menu or window itself, which egui also lists)
            .flat_map(|(l, top)| v.prev_pass.widgets.get_layer(*l).filter(|w| w.id != l.id.with("move")).map(move |w| (*l, *top, w)))
            .filter(|(_, _, w)| w.enabled && w.sense.is_focusable() && (w.sense.senses_click() || w.sense.senses_drag()))
            .filter(|(l, top, w)| w.rect.is_positive() && !junk(w.id, *l, w.rect, w.sense, *top))
            .map(|(_, _, w)| Target { id: w.id, rect: w.rect, slider: w.sense.senses_drag() && !w.sense.senses_click() })
            .collect()
    });
    // A window, menu or scroll area holding other controls is not a control itself.
    let holds = |t: &Target| {
        t.rect.height() > 60.0 && real.iter().filter(|o| o.id != t.id && o.rect.area() < t.rect.area() && t.rect.contains(o.rect.center())).take(2).count() >= 2
    };
    let mut out: Vec<Target> = real.iter().filter(|t| !holds(t)).copied().collect();
    for t in &mut out {
        if let Some(row) = ctx.data(|d| d.get_temp::<Rect>(t.id.with("pad-row"))) {
            t.rect = row;
        }
    }
    out.sort_by(|a, b| a.rect.top().total_cmp(&b.rect.top()).then(a.rect.left().total_cmp(&b.rect.left())));
    out
}

/// The next control from `from` in direction `d`: the nearest one that way, with those in line preferred.
pub(super) fn next(list: &[Target], from: Rect, d: Dir) -> Option<Id> {
    let c = from.center();
    list.iter()
        .filter_map(|t| {
            let r = t.rect;
            let o = r.center();
            let (ahead, gap, side, off) = match d {
                Dir::Up => (o.y < c.y - 1.0, from.top() - r.bottom(), (r.left() - from.right()).max(from.left() - r.right()), o.x - c.x),
                Dir::Down => (o.y > c.y + 1.0, r.top() - from.bottom(), (r.left() - from.right()).max(from.left() - r.right()), o.x - c.x),
                Dir::Left => (o.x < c.x - 1.0, from.left() - r.right(), (r.top() - from.bottom()).max(from.top() - r.bottom()), o.y - c.y),
                Dir::Right => (o.x > c.x + 1.0, r.left() - from.right(), (r.top() - from.bottom()).max(from.top() - r.bottom()), o.y - c.y),
            };
            ahead.then(|| (t.id, gap.max(0.0) + side.max(0.0) * 3.0 + off.abs() * 0.05))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(id, _)| id)
}

/// Where the focus starts. On a sidebar page that is the page itself, not the rail or the top bar.
pub(super) fn first(list: &[Target], page: bool) -> Option<Id> {
    list.iter().find(|t| !page || (t.rect.left() >= 48.0 && t.rect.top() >= 48.0)).or_else(|| list.first()).map(|t| t.id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{pos2, vec2};

    fn frame(ctx: &egui::Context, ui_code: impl FnMut(&egui::Context)) {
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(1280.0, 720.0))), ..Default::default() };
        let _ = ctx.run(input, ui_code);
    }

    #[test]
    fn a_window_keeps_the_controller_and_skips_its_frame() {
        let ctx = egui::Context::default();
        let mut ids = Vec::new();
        for _ in 0..3 {
            frame(&ctx, |ctx| {
                ids.clear();
                egui::CentralPanel::default().show(ctx, |ui| {
                    let _ = ui.button("behind");
                });
                egui::Window::new("Settings").fixed_pos(pos2(200.0, 150.0)).show(ctx, |ui| {
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        ids.push(ui.button("one").id);
                        ids.push(ui.button("two").id);
                        ids.push(ui.button("three").id);
                    });
                });
            });
        }
        let layers = scope(&ctx, false, true, false).unwrap();
        let list = targets(&ctx, &layers);
        let at = |id: Id| list.iter().find(|t| t.id == id).map(|t| t.rect);
        assert!(ids.iter().all(|id| at(*id).is_some()));
        assert_eq!(next(&list, at(ids[0]).unwrap(), Dir::Down), Some(ids[1]));
        assert_eq!(next(&list, at(ids[1]).unwrap(), Dir::Down), Some(ids[2]));
        assert_eq!(next(&list, at(ids[2]).unwrap(), Dir::Down), None);
        assert_eq!(next(&list, at(ids[2]).unwrap(), Dir::Up), Some(ids[1]));
        // only the three buttons: no title bar, window frame, handles or scroll area
        assert_eq!(list.len(), 3, "{list:?}");
        assert!(list.iter().all(|t| t.rect.height() < 40.0), "{list:?}");
    }

    #[test]
    fn a_slider_in_a_window_can_be_reached() {
        let ctx = egui::Context::default();
        let (mut slider, mut v) = (None, 1.0);
        for _ in 0..3 {
            frame(&ctx, |ctx| {
                egui::Window::new("Tool").fixed_pos(pos2(200.0, 150.0)).show(ctx, |ui| {
                    let _ = ui.button("one");
                    slider = Some(ui.add(egui::Slider::new(&mut v, 0.0..=2.0).show_value(false)).id);
                });
            });
        }
        let list = targets(&ctx, &scope(&ctx, false, true, false).unwrap());
        assert!(list.iter().any(|t| Some(t.id) == slider && t.slider), "{list:?}");
    }

    #[test]
    fn a_menu_does_not_leak_to_the_page() {
        let ctx = egui::Context::default();
        let mut inside = Vec::new();
        let mut behind = None;
        for _ in 0..3 {
            frame(&ctx, |ctx| {
                inside.clear();
                egui::CentralPanel::default().show(ctx, |ui| {
                    behind = Some(ui.button("behind").id);
                });
                egui::Area::new(Id::new("menu")).order(Order::Foreground).fixed_pos(pos2(100.0, 100.0)).show(ctx, |ui| {
                    inside.push(ui.button("play").id);
                    inside.push(ui.button("folder").id);
                });
            });
        }
        let list = targets(&ctx, &scope(&ctx, true, false, false).unwrap());
        assert_eq!(list.iter().map(|t| t.id).collect::<Vec<_>>(), inside);
        assert!(!list.iter().any(|t| Some(t.id) == behind));
    }

    #[test]
    fn down_from_a_header_lands_on_the_switch_row_below() {
        let ctx = egui::Context::default();
        let t = |name: &str, x: f32, y: f32, w: f32| Target { id: Id::new(name), rect: Rect::from_min_size(pos2(x, y), vec2(w, 20.0)), slider: false };
        let (head, switch, below) = (t("head", 0.0, 0.0, 80.0), t("switch", 700.0, 30.0, 38.0), t("below", 0.0, 60.0, 80.0));
        assert_eq!(next(&[head, switch, below], head.rect, Dir::Down), Some(below.id));
        set_row(&ctx, switch.id, Rect::from_min_size(pos2(0.0, 30.0), vec2(740.0, 20.0)));
        let row = Target { rect: ctx.data(|d| d.get_temp(switch.id.with("pad-row"))).unwrap(), ..switch };
        assert_eq!(next(&[head, row, below], head.rect, Dir::Down), Some(switch.id));
    }
}
