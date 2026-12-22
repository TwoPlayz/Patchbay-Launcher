//! Goes from one thing to the next with a controller or the arrow keys.
//!
//! egui does this too, but not into a row that can be clicked itself and has buttons in it, not to
//! what is scrolled out of view, and not into an open menu.

use crate::pads::Button;
use crate::screens::Screen;
use eframe::egui::style::ScrollAnimation;
use eframe::egui::{
    Context, Id, LayerId, Order, Popup, Pos2, Rect, Response, ScrollArea, Ui, Vec2, WidgetRect,
    pos2, vec2,
};
use patchbay_core::ModId;
use std::collections::HashMap;

/// What the last frame left for the next press.
#[derive(Clone, Default)]
struct Marks {
    /// Where to begin.
    start: Option<Id>,
    /// Everything to type in, with its text.
    fields: Vec<(Id, String)>,
    /// What can be scrolled.
    regions: Vec<(LayerId, Rect)>,
    /// How far, by the first region with this point in it.
    scroll: Option<(LayerId, Pos2, Vec2, bool)>,
}

/// The marks of this frame and of the one before.
#[derive(Clone, Default)]
struct Frames {
    now: Marks,
    last: Marks,
}

fn frames<R>(context: &Context, act: impl FnOnce(&mut Frames) -> R) -> R {
    context.data_mut(|data| act(data.get_temp_mut_or_default(Id::NULL)))
}

/// A new frame begins.
pub fn begin(context: &Context) {
    frames(context, |frames| {
        frames.last = std::mem::take(&mut frames.now);
    });
}

/// Whoever comes here with a controller begins at this. The last one counts.
pub fn start(response: &Response) {
    start_at(&response.ctx, response.id);
}

pub fn start_at(context: &Context, id: Id) {
    frames(context, |frames| frames.now.start = Some(id));
}

/// Back to where one begins.
pub fn begin_again(context: &Context) {
    if let Some(start) = frames(context, |frames| frames.last.start) {
        context.memory_mut(|memory| memory.request_focus(start));
    }
}

/// Something to type in.
pub fn is_field(response: &Response, text: &str) {
    let field = (response.id, text.to_owned());
    frames(&response.ctx, |frames| frames.now.fields.push(field));
    follow(response);
}

/// Scrolls to something as soon as it has the focus.
pub fn follow(response: &Response) {
    if response.gained_focus() {
        response.scroll_to_me(None);
    }
}

/// Whether the keys go into a field. To be called after everything was drawn.
pub fn is_typing(context: &Context) -> bool {
    let focused = context.memory(|memory| memory.focused());
    let is_focused = |(id, _): &(Id, String)| Some(*id) == focused;
    frames(context, |frames| frames.now.fields.iter().any(is_focused))
}

/// The text of the field with this id, if it was there in the last frame.
pub fn text_of(context: &Context, id: Id) -> Option<String> {
    frames(context, |frames| {
        let mut fields = frames.last.fields.iter();
        fields
            .find(|(field, _)| *field == id)
            .map(|(_, text)| text.clone())
    })
}

/// A list that also scrolls when a controller asks for it.
pub fn scroll<R>(ui: &mut Ui, area: ScrollArea, add: impl FnOnce(&mut Ui) -> R) -> R {
    let output = area.show(ui, |ui| {
        let result = add(ui);
        scrolls(ui);
        result
    });
    region(ui, output.inner_rect);
    output.inner
}

/// For lists that only draw what can be seen: the place they are in. Their contents end with
/// [`scrolls`], because a list in a list would take the movement for itself.
pub fn region(ui: &Ui, rect: Rect) {
    let region = (ui.layer_id(), rect);
    frames(ui.ctx(), |frames| frames.now.regions.push(region));
}

pub fn scrolls(ui: &Ui) {
    let (layer, clip) = (ui.layer_id(), ui.clip_rect());
    let found = frames(ui.ctx(), |frames| {
        let is_meant =
            |(of, at, ..): &mut (LayerId, Pos2, Vec2, bool)| *of == layer && clip.contains(*at);
        frames.now.scroll.take_if(is_meant)
    });
    if let Some((.., by, is_smooth)) = found {
        let animation = if is_smooth {
            ui.style().scroll_animation
        } else {
            ScrollAnimation::none()
        };
        ui.scroll_with_delta_animation(-by, animation);
    }
}

/// What is on the screen. Every place remembers where the player was in it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Place {
    pub screen: Screen,
    pub page: Option<ModId>,
    pub level: Level,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Level {
    Screen,
    Dialog(Id),
    Popup,
}

#[derive(Default)]
pub struct Focus {
    /// Whether the player uses a controller, so that there is always something with the focus.
    pub is_wanted: bool,
    last: HashMap<Place, (Id, Rect)>,
    before: Option<Place>,
}

impl Focus {
    /// Keeps the focus on something as long as a controller is in use.
    pub fn keep(&mut self, context: &Context, place: Place) {
        let is_new = self.before.as_ref() != Some(&place);
        self.last.retain(|known, _| match place.level {
            // What was closed starts over when it is opened again.
            Level::Screen => known.level == Level::Screen,
            Level::Dialog(_) => known.level != Level::Popup,
            Level::Popup => true,
        });
        let before = self.before.replace(place.clone());
        if is_new {
            // The tabs at the top are on every screen, and would keep the focus.
            let is_same_screen =
                before.is_some_and(|b| (b.screen, &b.page) == (place.screen, &place.page));
            if self.is_wanted && !is_same_screen {
                context.memory_mut(|memory| {
                    if let Some(id) = memory.focused() {
                        memory.surrender_focus(id);
                    }
                });
            }
            // The widgets known so far are those of the place before.
            context.request_repaint();
            return;
        }
        let spots = spots(context);
        let focused = context.memory(|memory| memory.focused());
        if let Some(spot) = spots.iter().find(|spot| Some(spot.id) == focused) {
            self.last.insert(place, (spot.id, spot.rect));
            return;
        }
        if !self.is_wanted {
            return;
        }
        let find = |id: Id| spots.iter().find(|spot| spot.id == id);
        let spot = match self.last.get(&place) {
            Some((id, rect)) => find(*id).or_else(|| nearest(&spots, *rect)),
            None => {
                let start = frames(context, |frames| frames.last.start);
                start.and_then(find).or(spots.first())
            }
        };
        if let Some(spot) = spot {
            context.memory_mut(|memory| memory.request_focus(spot.id));
            context.request_repaint();
        }
    }

    /// `in_order` is for guitars, which only know the one before and the next one.
    pub fn go(&mut self, context: &Context, direction: Button, in_order: bool) {
        let spots = spots(context);
        let focused = context.memory(|memory| memory.focused());
        let current = spots.iter().position(|spot| Some(spot.id) == focused);
        let Some(current) = current else {
            // The first press only shows where one is.
            let start = frames(context, |frames| frames.last.start);
            let start = spots.iter().find(|spot| Some(spot.id) == start);
            match start.or(spots.first()) {
                Some(spot) => context.memory_mut(|memory| memory.request_focus(spot.id)),
                None => scroll_step(context, None, direction),
            }
            return;
        };
        let at = &spots[current];
        let region = region_of(context, at);
        let next = if in_order {
            // Everywhere else there is text to read at the end.
            let is_round = self.before.as_ref().is_some_and(|place| {
                let is_free = place.page.is_none() && place.level == Level::Screen;
                is_free && place.screen.is_in_instance()
            });
            let count = spots.len();
            match direction {
                Button::Up | Button::Left if current == 0 => is_round.then(|| count - 1),
                Button::Up | Button::Left => Some(current - 1),
                _ if current + 1 == count => is_round.then_some(0),
                _ => Some(current + 1),
            }
        } else if !at.is_visible() && spots.iter().any(Spot::is_visible) {
            // It was scrolled away. What can be seen is where the player looks.
            let seen: Vec<_> = spots.iter().filter(|s| s.is_visible()).copied().collect();
            let near = nearest(&seen, at.rect).map(|spot| spot.id);
            spots.iter().position(|spot| Some(spot.id) == near)
        } else {
            next(&spots, current, direction, region)
        };
        match next {
            Some(next) if !is_far(at.rect, spots[next].rect, region, direction) => {
                context.memory_mut(|memory| memory.request_focus(spots[next].id));
            }
            _ => scroll_step(context, region, direction),
        }
    }
}

/// Something that can have the focus.
#[derive(Debug, Clone, Copy)]
struct Spot {
    id: Id,
    layer: LayerId,
    rect: Rect,
    /// The part that can be seen.
    seen: Rect,
}

impl Spot {
    fn is_visible(&self) -> bool {
        self.seen.is_positive()
    }
}

/// Where the focus can go: into the open menu, else into the dialog, else into the screen.
fn spots(context: &Context) -> Vec<Spot> {
    let fields = frames(context, |frames| frames.last.fields.clone());
    let widgets: Vec<WidgetRect> = context.viewport(|viewport| {
        let layers = viewport.prev_pass.widgets.layers();
        layers.flat_map(|(_, list)| list.iter().copied()).collect()
    });
    let is_menu = Popup::is_any_open(context);
    context.memory(|memory| {
        let is_open = |widget: &&WidgetRect| {
            let layer = widget.layer_id;
            let is_in_menu =
                layer.order == Order::Foreground && memory.top_modal_layer() != Some(layer);
            memory.allows_interaction(layer) && (!is_menu || is_in_menu)
        };
        let is_useful = |widget: &&WidgetRect| {
            // Only scroll bars and fields can be dragged. The bars need no focus.
            let is_field = fields.iter().any(|(id, _)| *id == widget.id);
            // A click on a menu itself brings it to the front.
            let is_menu_itself = widget.id == widget.layer_id.id.with("move");
            widget.enabled
                && !is_menu_itself
                && widget.sense.is_focusable()
                && widget.sense.senses_click()
                && widget.rect.is_positive()
                && (is_field || !widget.sense.senses_drag())
        };
        let found = widgets.iter().filter(is_open).filter(is_useful);
        found
            .map(|widget| Spot {
                id: widget.id,
                layer: widget.layer_id,
                rect: widget.rect,
                seen: widget.interact_rect,
            })
            .collect()
    })
}

fn region_of(context: &Context, spot: &Spot) -> Option<Rect> {
    let regions = frames(context, |frames| frames.last.regions.clone());
    let is_around = |(layer, rect): &&(LayerId, Rect)| {
        *layer == spot.layer && rect.x_range().contains(spot.rect.center().x) && {
            // Scrolled out of it, or in it. What stands above a list has another place.
            !spot.is_visible() || rect.contains(spot.seen.center())
        }
    };
    regions.iter().find(is_around).map(|(_, rect)| *rect)
}

/// A press that leads nowhere near shows more of the text in between.
fn is_far(from: Rect, to: Rect, region: Option<Rect>, direction: Button) -> bool {
    let Some(region) = region else { return false };
    let gap = match direction {
        Button::Up => from.top() - to.bottom(),
        Button::Down => to.top() - from.bottom(),
        _ => return false,
    };
    gap > region.height() * 0.8 && !region.intersects(to)
}

fn scroll_step(context: &Context, region: Option<Rect>, direction: Button) {
    let by = match direction {
        Button::Up => -120.0,
        Button::Down => 120.0,
        _ => return,
    };
    scroll_by(context, region, vec2(0.0, by), true);
}

/// Without a region it is the largest one that can be reached.
fn scroll_by(context: &Context, region: Option<Rect>, by: Vec2, is_smooth: bool) {
    let regions = frames(context, |frames| frames.last.regions.clone());
    let is_menu = Popup::is_any_open(context);
    let area = |rect: &Rect| rect.area();
    let found = context.memory(|memory| {
        let is_open = |(layer, rect): &&(LayerId, Rect)| {
            let is_in_menu =
                layer.order == Order::Foreground && memory.top_modal_layer() != Some(*layer);
            memory.allows_interaction(*layer)
                && (!is_menu || is_in_menu)
                && region.is_none_or(|region| region == *rect)
        };
        let open = regions.iter().filter(is_open);
        open.max_by(|(_, a), (_, b)| area(a).total_cmp(&area(b)))
            .copied()
    });
    if let Some((layer, rect)) = found {
        let order = (layer, rect.center(), by, is_smooth);
        frames(context, |frames| frames.now.scroll = Some(order));
        context.request_repaint();
    }
}

/// For the stick, a little in every frame.
pub fn glide(context: &Context, by: f32) {
    scroll_by(context, focused_region(context), vec2(0.0, by), false);
}

/// Almost a whole page.
pub fn turn_page(context: &Context, is_down: bool) {
    let region = focused_region(context);
    let height = region.map_or(400.0, |region| region.height() * 0.85);
    let by = if is_down { height } else { -height };
    scroll_by(context, region, vec2(0.0, by), true);
}

fn focused_region(context: &Context) -> Option<Rect> {
    let focused = context.memory(|memory| memory.focused());
    let spots = spots(context);
    let spot = spots.iter().find(|spot| Some(spot.id) == focused)?;
    region_of(context, spot)
}

fn nearest(spots: &[Spot], rect: Rect) -> Option<&Spot> {
    let far = |spot: &Spot| spot.rect.center().distance(rect.center());
    spots.iter().min_by(|a, b| far(a).total_cmp(&far(b)))
}

/// What a player means by a direction: the closest one there, rather straight ahead than aside.
fn next(spots: &[Spot], current: usize, direction: Button, region: Option<Rect>) -> Option<usize> {
    let from = spots[current].rect;
    let can_be_meant = |spot: &Spot| {
        // What is scrolled out of view lies behind other things. Only from inside of the same
        // list it is the next one.
        spot.is_visible()
            || spot.layer == spots[current].layer
                && region.is_some_and(|region| region.x_range().contains(spot.rect.center().x))
    };
    // Beside the list, as the panel next to the tiles.
    let is_beside =
        |spot: &Spot| region.is_some_and(|region| !region.x_range().contains(spot.rect.center().x));
    let others = spots.iter().enumerate();
    others
        .filter(|(index, spot)| *index != current && can_be_meant(spot))
        .filter_map(|(index, spot)| {
            Some((index, way(from, spot.rect, direction, is_beside(spot))?))
        })
        .min_by(|(_, a), (_, b)| a.total_cmp(b))
        .map(|(index, _)| index)
}

/// How far it is, or `None` if it is not in this direction.
fn way(from: Rect, to: Rect, direction: Button, is_beside: bool) -> Option<f32> {
    let is_sideways = matches!(direction, Button::Left | Button::Right);
    let is_around = from.contains_rect(to) || to.contains_rect(from);
    if is_around && !is_sideways {
        return None;
    }
    // Turned so that the direction is always to the right.
    let turn = |rect: Rect| {
        let turn = |at: Pos2| match direction {
            Button::Left => pos2(-at.x, at.y),
            Button::Up => pos2(-at.y, at.x),
            Button::Down => pos2(at.y, at.x),
            _ => at,
        };
        Rect::from_two_pos(turn(rect.min), turn(rect.max))
    };
    // A row counts as its middle for the buttons in it.
    let point = |rect: Rect| Rect::from_center_size(rect.center(), Vec2::ZERO);
    let (from, to) = match (from.contains_rect(to), to.contains_rect(from)) {
        (true, _) => (turn(point(from)), turn(to)),
        (_, true) => (turn(from), turn(point(to))),
        _ => (turn(from), turn(to)),
    };
    let slack = 0.5 * from.width().min(to.width());
    if to.left() < from.right() - slack || to.center().x <= from.center().x {
        return None;
    }
    let ahead = (to.left() - from.right()).max(0.0);
    let aside = (to.top() - from.bottom())
        .max(from.top() - to.bottom())
        .max(0.0);
    let mut far = 0.0;
    if is_sideways && aside > 0.0 {
        // Another line is only meant if this one has nothing more.
        if aside > 48.0 && !is_beside {
            return None;
        }
        far = 10_000.0;
    }
    let middle = (to.center().y - from.center().y).abs();
    let middle = if is_around { 0.0 } else { middle };
    Some(far + ahead + 3.0 * aside + 0.3 * middle)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f32, y: f32, width: f32, height: f32) -> Rect {
        Rect::from_min_size(pos2(x, y), vec2(width, height))
    }

    fn go(rects: &[Rect], from: usize, direction: Button) -> Option<usize> {
        let spot = |(index, rect): (usize, &Rect)| Spot {
            id: Id::new(index),
            layer: LayerId::background(),
            rect: *rect,
            seen: *rect,
        };
        let spots: Vec<_> = rects.iter().enumerate().map(spot).collect();
        next(&spots, from, direction, None)
    }

    #[test]
    fn a_row_and_its_buttons_can_be_reached() {
        // Two rows, each with a switch on the left and two buttons on the right.
        let row = |y: f32| {
            [
                rect(0.0, y, 1000.0, 60.0),
                rect(10.0, y + 18.0, 42.0, 24.0),
                rect(860.0, y + 13.0, 34.0, 34.0),
                rect(900.0, y + 13.0, 34.0, 34.0),
            ]
        };
        let all = [row(0.0), row(68.0)].concat();
        assert_eq!(go(&all, 0, Button::Right), Some(2));
        assert_eq!(go(&all, 2, Button::Right), Some(3));
        assert_eq!(go(&all, 3, Button::Right), None);
        assert_eq!(go(&all, 2, Button::Left), Some(0));
        let without_folder = [&all[..2], &all[3..]].concat();
        assert_eq!(
            go(&without_folder, 2, Button::Left),
            Some(0),
            "not the next row"
        );
        assert_eq!(go(&all, 0, Button::Left), Some(1));
        assert_eq!(go(&all, 1, Button::Right), Some(0));
        assert_eq!(go(&all, 0, Button::Down), Some(4));
        assert_eq!(go(&all, 4, Button::Up), Some(0));
        for (from, to) in [(1, 5), (2, 6), (3, 7)] {
            assert_eq!(
                go(&all, from, Button::Down),
                Some(to),
                "stays in its column"
            );
            assert_eq!(go(&all, to, Button::Up), Some(from));
        }
    }

    #[test]
    fn tiles_and_the_panel_beside_them() {
        let tiles = [
            rect(0.0, 100.0, 160.0, 150.0),
            rect(170.0, 100.0, 160.0, 150.0),
            rect(0.0, 260.0, 160.0, 150.0),
        ];
        let panel = [
            rect(500.0, 80.0, 260.0, 54.0),
            rect(500.0, 200.0, 260.0, 34.0),
        ];
        let all = [&tiles[..], &panel[..]].concat();
        assert_eq!(go(&all, 0, Button::Right), Some(1));
        assert_eq!(go(&all, 1, Button::Right), Some(4));
        assert_eq!(go(&all, 3, Button::Left), Some(1));
        assert_eq!(go(&all, 1, Button::Down), Some(2));
        assert_eq!(go(&all, 0, Button::Down), Some(2));
        assert_eq!(go(&all, 3, Button::Down), Some(4));
        assert_eq!(go(&all, 0, Button::Up), None);
    }
}
