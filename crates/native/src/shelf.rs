//! The cards in their places. Press and hold one and it lifts; drag it and the
//! others glide out of its way. `Board` is the movement, `Shelf` the widget that
//! draws it, a frame for every refresh while anything is moving.

use std::time::{Duration, Instant};

use edgemon_core::config::Card;
use iced::advanced::widget::{tree, Tree, Widget};
use iced::advanced::{layout, mouse, renderer, Clipboard, Layout, Renderer as _, Shell};
use iced::{
    border, touch, window, Border, Color, Element, Event, Length, Point, Rectangle, Renderer,
    Shadow, Size, Theme, Transformation, Vector,
};

/// How long a card is held before it is picked up.
pub const HOLD: Duration = Duration::from_millis(300);
/// How long before it starts to give under the press, so a click does not.
const GIVE_AFTER: Duration = Duration::from_millis(90);
/// How far it shrinks while being held, and grows once picked up.
const GIVE: f32 = 0.05;
const RISE: f32 = 0.06;
/// How much darker the other cards go while one is carried.
const DIM: f32 = 0.35;
/// Where cards sit side by side, how far the pointer travels after one swap
/// before there can be another.
const TRAVEL: f32 = 8.0;

/// A card, and which of its panels (one for each disk).
pub type Key = (Card, usize);

/// Where the layout puts a panel.
#[derive(Debug, Clone, Copy)]
pub struct Slot {
    pub key: Key,
    pub at: Rectangle,
}

/// A value that is pulled to where it should be, so movement starts and stops
/// gently and can change its mind half way.
#[derive(Debug, Clone, Copy, Default)]
struct Spring {
    at: f32,
    speed: f32,
}

impl Spring {
    fn still(at: f32) -> Self {
        Self { at, speed: 0.0 }
    }

    /// `damping` under 1 overshoots a little.
    fn step(&mut self, to: f32, stiffness: f32, damping: f32, seconds: f32) {
        let mut left = seconds;
        while left > 0.0 {
            let step = left.min(0.004);
            let pull = stiffness * stiffness * (to - self.at);
            self.speed += (pull - 2.0 * damping * stiffness * self.speed) * step;
            self.at += self.speed * step;
            left -= step;
        }
    }

    /// Settles on `to` once it is closer than `near` and hardly moving.
    fn rest(&mut self, to: f32, near: f32) -> bool {
        let there = (self.at - to).abs() < near && self.speed.abs() < near * 20.0;
        if there {
            *self = Self::still(to);
        }
        there
    }
}

/// Where a panel is drawn just now.
#[derive(Debug, Clone, Copy)]
struct Pose {
    key: Key,
    x: Spring,
    y: Spring,
}

#[derive(Debug)]
struct Press {
    card: Card,
    pointer: Point,
    /// Set by the first frame after the press.
    since: Option<Instant>,
    /// The pointer left before the card was picked up: neither click nor drag.
    gone: bool,
    carried: Option<Carried>,
}

#[derive(Debug)]
struct Carried {
    /// Where the pointer and the card's panels were when it was picked up.
    from: Point,
    panels: Vec<(Key, Point)>,
    /// The order when a move was asked for: nothing more until it has happened.
    asked: Vec<Key>,
    /// Side by side only: the card last swapped with, and where.
    last: Option<Card>,
    swapped_at: Option<Point>,
}

/// The movement of the cards.
#[derive(Debug, Default)]
pub struct Board {
    press: Option<Press>,
    /// The card drawn apart from the rest: pressed, carried or settling back.
    raised: Option<Card>,
    poses: Vec<Pose>,
    give: Spring,
    rise: Spring,
    frame: Option<Instant>,
}

/// Start and length of a rectangle along the strip.
fn along(at: Rectangle, vertical: bool) -> (f32, f32) {
    if vertical {
        (at.y, at.height)
    } else {
        (at.x, at.width)
    }
}

/// Whether the cards are one to a row, so they can only trade places in line.
fn in_line(slots: &[Slot], vertical: bool) -> bool {
    let across = |at: Rectangle| if vertical { at.x } else { at.y };
    slots.windows(2).all(|pair| (across(pair[0].at) - across(pair[1].at)).abs() < 0.5)
}

/// The room every panel of a card takes up.
fn around(rects: impl Iterator<Item = Rectangle>) -> Option<Rectangle> {
    rects.reduce(|a, b| a.union(&b))
}

fn of(slots: &[Slot], card: Card) -> Option<Rectangle> {
    around(slots.iter().filter(|slot| slot.key.0 == card).map(|slot| slot.at))
}

impl Board {
    /// Whether a button is down on a card.
    pub fn pressed(&self) -> bool {
        self.press.is_some()
    }

    /// Whether a card has been picked up and not let go.
    pub fn carrying(&self) -> bool {
        self.press.as_ref().is_some_and(|press| press.carried.is_some())
    }

    /// Whether anything is out of its place or about to be.
    pub fn active(&self) -> bool {
        self.press.is_some() || self.raised.is_some() || !self.poses.is_empty()
    }

    /// The button went down. True if it was on a card.
    pub fn press(&mut self, pointer: Point, slots: &[Slot]) -> bool {
        let Some(slot) = slots.iter().find(|slot| slot.at.contains(pointer)) else {
            return false;
        };
        let card = slot.key.0;
        if self.raised != Some(card) {
            (self.give, self.rise) = (Spring::default(), Spring::default());
        }
        self.raised = Some(card);
        self.press = Some(Press { card, pointer, since: None, gone: false, carried: None });
        self.frame = None;
        self.follow(slots);
        true
    }

    /// The pointer moved with the button down. Answers with the card being
    /// carried and the one whose place it should now take.
    pub fn moved(&mut self, to: Point, slots: &[Slot], vertical: bool) -> Option<(Card, Card)> {
        let press = self.press.as_mut()?;
        press.pointer = to;
        if press.carried.is_none() && !of(slots, press.card).is_some_and(|at| at.contains(to)) {
            press.gone = true;
        }
        self.reorder(slots, vertical)
    }

    /// The button came up. Answers with the card if this was a click.
    pub fn release(&mut self) -> Option<Card> {
        let press = self.press.take()?;
        self.frame = None;
        (press.carried.is_none() && !press.gone).then_some(press.card)
    }

    /// Keeps a pose for every panel there is.
    fn follow(&mut self, slots: &[Slot]) {
        self.poses.retain(|pose| slots.iter().any(|slot| slot.key == pose.key));
        for slot in slots {
            if !self.poses.iter().any(|pose| pose.key == slot.key) {
                let (x, y) = (Spring::still(slot.at.x), Spring::still(slot.at.y));
                self.poses.push(Pose { key: slot.key, x, y });
            }
        }
    }

    /// How far the carried card has come, kept on the strip.
    fn travel(&self, carried: &Carried, pointer: Point, slots: &[Slot], vertical: bool) -> Vector {
        let mut by = pointer - carried.from;
        if in_line(slots, vertical) {
            if vertical {
                by.x = 0.0;
            } else {
                by.y = 0.0;
            }
        }
        let sized = |(key, from): &(Key, Point)| {
            let slot = slots.iter().find(|slot| slot.key == *key)?;
            Some(Rectangle::new(*from, slot.at.size()))
        };
        let card = around(carried.panels.iter().filter_map(sized));
        let strip = around(slots.iter().map(|slot| slot.at));
        if let (Some(card), Some(strip)) = (card, strip) {
            let keep = |by: f32, low: f32, high: f32| by.clamp(low.min(high), high.max(low));
            by.x = keep(by.x, strip.x - card.x, strip.x + strip.width - card.x - card.width);
            by.y = keep(by.y, strip.y - card.y, strip.y + strip.height - card.y - card.height);
        }
        by
    }

    fn reorder(&mut self, slots: &[Slot], vertical: bool) -> Option<(Card, Card)> {
        let press = self.press.as_ref()?;
        let carried = press.carried.as_ref()?;
        let (card, pointer) = (press.card, press.pointer);
        let order: Vec<Key> = slots.iter().map(|slot| slot.key).collect();
        if carried.asked == order {
            return None;
        }
        let by = self.travel(carried, pointer, slots, vertical);
        let own = of(slots, card)?;
        let moved = around(carried.panels.iter().filter_map(|(key, from)| {
            let slot = slots.iter().find(|slot| slot.key == *key)?;
            Some(Rectangle::new(*from + by, slot.at.size()))
        }))?;

        // Whether the last swap still counts.
        let mut forget = false;
        let onto = if in_line(slots, vertical) {
            // Past the middle of the neighbour, leading edge first.
            let (start, length) = along(moved, vertical);
            let first = slots.iter().position(|slot| slot.key.0 == card)?;
            let after = slots.iter().rposition(|slot| slot.key.0 == card)? + 1;
            let middle = |slot: &Slot| {
                let (at, long) = along(of(slots, slot.key.0)?, vertical);
                Some(at + long / 2.0)
            };
            let before = slots[..first].last().filter(|s| middle(s).is_some_and(|m| start < m));
            let next = slots[after..]
                .first()
                .filter(|s| middle(s).is_some_and(|m| start + length > m));
            before.or(next).map(|slot| slot.key.0)
        } else {
            let centre = moved.center();
            let under = slots
                .iter()
                .find(|slot| slot.key.0 != card && slot.at.contains(centre))
                .map(|slot| slot.key.0);
            let settled = carried.swapped_at.is_none_or(|from| from.distance(pointer) >= TRAVEL);
            forget = under.is_none() || own.contains(centre);
            under.filter(|under| settled && (forget || carried.last != Some(*under)))
        };

        let carried = self.press.as_mut()?.carried.as_mut()?;
        if forget {
            carried.last = None;
        }
        let onto = onto?;
        carried.asked = order;
        carried.last = Some(onto);
        carried.swapped_at = Some(pointer);
        Some((card, onto))
    }

    /// Another frame. The first answer is whether to ask for one more.
    pub fn frame(
        &mut self,
        now: Instant,
        slots: &[Slot],
        vertical: bool,
    ) -> (bool, Option<(Card, Card)>) {
        let seconds = self
            .frame
            .map_or(0.0, |last| now.saturating_duration_since(last).as_secs_f32().min(0.05));
        self.frame = Some(now);
        self.follow(slots);

        let (mut waiting, mut giving) = (false, false);
        if let Some(press) = &mut self.press {
            let held = now.saturating_duration_since(*press.since.get_or_insert(now));
            if press.carried.is_none() && !press.gone {
                if held >= HOLD {
                    let panels = self
                        .poses
                        .iter()
                        .filter(|pose| pose.key.0 == press.card)
                        .map(|pose| (pose.key, Point::new(pose.x.at, pose.y.at)))
                        .collect();
                    let from = press.pointer;
                    press.carried = Some(Carried {
                        from,
                        panels,
                        asked: Vec::new(),
                        last: None,
                        swapped_at: None,
                    });
                } else {
                    (waiting, giving) = (true, held >= GIVE_AFTER);
                }
            }
        }
        let mv = self.reorder(slots, vertical);

        let up = if self.carrying() { 1.0 } else { 0.0 };
        let down = if giving { 1.0 } else { 0.0 };
        self.give.step(down, 24.0, 1.0, seconds);
        // Picking up springs a little past; putting down does not.
        self.rise.step(up, 30.0, if up > 0.0 { 0.55 } else { 1.0 }, seconds);
        let mut settled = self.give.rest(down, 0.01) & self.rise.rest(up, 0.01);

        let held = self.press.as_ref().and_then(|press| {
            let carried = press.carried.as_ref()?;
            Some((self.travel(carried, press.pointer, slots, vertical), carried.panels.clone()))
        });
        for pose in &mut self.poses {
            let Some(slot) = slots.iter().find(|slot| slot.key == pose.key) else {
                continue;
            };
            let under_pointer = held.as_ref().and_then(|(by, panels)| {
                panels.iter().find(|(key, _)| *key == pose.key).map(|(_, from)| *from + *by)
            });
            if let Some(at) = under_pointer {
                (pose.x, pose.y) = (Spring::still(at.x), Spring::still(at.y));
            } else {
                pose.x.step(slot.at.x, 26.0, 1.0, seconds);
                pose.y.step(slot.at.y, 26.0, 1.0, seconds);
                settled &= pose.x.rest(slot.at.x, 0.3) & pose.y.rest(slot.at.y, 0.3);
            }
        }

        if self.press.is_none() && settled {
            self.poses.clear();
            self.raised = None;
        }
        let busy = waiting || !settled || mv.is_some();
        if !busy {
            // The next movement starts from a standstill, however long it is.
            self.frame = None;
        }
        (busy, mv)
    }

    /// How far from its slot a panel is drawn.
    pub fn offset(&self, slot: &Slot) -> Vector {
        self.poses
            .iter()
            .find(|pose| pose.key == slot.key)
            .map_or(Vector::ZERO, |pose| Vector::new(pose.x.at - slot.at.x, pose.y.at - slot.at.y))
    }

    pub fn raised(&self) -> Option<Card> {
        self.raised
    }

    /// The size the raised card is drawn at.
    pub fn scale(&self) -> f32 {
        1.0 - GIVE * self.give.at + RISE * self.rise.at
    }

    /// How far picked up it looks, 0 to 1.
    pub fn lifted(&self) -> f32 {
        self.rise.at.clamp(0.0, 1.0)
    }
}

#[derive(Default)]
struct State {
    board: Board,
    /// Flips every moving frame, to have the whole area painted again.
    tick: bool,
}

/// The widget. Each card comes with its slot, measured from the top left.
pub struct Shelf<'a, M> {
    pub slots: Vec<Slot>,
    pub cards: Vec<Element<'a, M>>,
    pub size: Size,
    pub vertical: bool,
    /// The corner radius of a card, for the outline of the carried one.
    pub corner: f32,
    pub outline: f32,
    pub accent: Color,
    /// A card was dragged onto another.
    pub on_move: Box<dyn Fn(Card, Card) -> M + 'a>,
    /// A card was clicked.
    pub on_tap: Box<dyn Fn(Card) -> M + 'a>,
}

impl<M> Widget<M, Theme, Renderer> for Shelf<'_, M> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn children(&self) -> Vec<Tree> {
        self.cards.iter().map(Tree::new).collect()
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&self.cards);
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fixed(self.size.width), Length::Fixed(self.size.height))
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        _limits: &layout::Limits,
    ) -> layout::Node {
        let children = self
            .cards
            .iter_mut()
            .zip(&mut tree.children)
            .zip(&self.slots)
            .map(|((card, tree), slot)| {
                let limits = layout::Limits::new(Size::ZERO, slot.at.size());
                let node = card.as_widget_mut().layout(tree, renderer, &limits);
                node.move_to(slot.at.position())
            })
            .collect();
        layout::Node::with_children(self.size, children)
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
        viewport: &Rectangle,
    ) {
        let carrying = tree.state.downcast_ref::<State>().board.carrying();
        // Nothing underneath lights up as a card is carried over it.
        let pointing = if carrying { mouse::Cursor::Unavailable } else { cursor };
        for ((card, tree), layout) in
            self.cards.iter_mut().zip(&mut tree.children).zip(layout.children())
        {
            card.as_widget_mut()
                .update(tree, event, layout, pointing, renderer, clipboard, shell, viewport);
        }
        // A button on a card keeps its own presses.
        if shell.is_event_captured() {
            return;
        }
        let state = tree.state.downcast_mut::<State>();
        let origin = layout.position();
        let point = cursor.position().map(|at| Point::new(at.x - origin.x, at.y - origin.y));
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
            | Event::Touch(touch::Event::FingerPressed { .. }) => {
                if point.is_some_and(|point| state.board.press(point, &self.slots)) {
                    shell.capture_event();
                    shell.request_redraw();
                }
            }
            Event::Mouse(mouse::Event::CursorMoved { .. })
            | Event::Touch(touch::Event::FingerMoved { .. }) => {
                if let Some(point) = point.filter(|_| state.board.pressed()) {
                    if let Some((card, onto)) =
                        state.board.moved(point, &self.slots, self.vertical)
                    {
                        shell.publish((self.on_move)(card, onto));
                    }
                    shell.request_redraw();
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
            | Event::Touch(
                touch::Event::FingerLifted { .. } | touch::Event::FingerLost { .. },
            ) => {
                if state.board.pressed() {
                    if let Some(card) = state.board.release() {
                        shell.publish((self.on_tap)(card));
                    }
                    shell.request_redraw();
                }
            }
            Event::Window(window::Event::RedrawRequested(now)) if state.board.active() => {
                let (again, mv) = state.board.frame(*now, &self.slots, self.vertical);
                state.tick = !state.tick;
                if let Some((card, onto)) = mv {
                    shell.publish((self.on_move)(card, onto));
                }
                if again {
                    shell.request_redraw();
                }
            }
            _ => {}
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_ref::<State>();
        let board = &state.board;
        let bounds = layout.bounds();
        if board.active() {
            // Invisible, but different each frame, so no trail is left behind
            // by painting only what seems to have changed.
            let alpha = if state.tick { 0.004 } else { 0.002 };
            renderer.fill_quad(
                renderer::Quad { bounds: bounds.expand(12.0), ..renderer::Quad::default() },
                Color { a: alpha, ..Color::BLACK },
            );
        }
        let cursor = if board.carrying() { mouse::Cursor::Unavailable } else { cursor };
        let cards: Vec<_> = self
            .cards
            .iter()
            .zip(&tree.children)
            .zip(layout.children())
            .zip(&self.slots)
            .collect();
        let raised = |slot: &Slot| board.raised() == Some(slot.key.0);

        for &(((card, tree), layout), slot) in cards.iter().filter(|(_, slot)| !raised(slot)) {
            let offset = board.offset(slot);
            let paint = |renderer: &mut Renderer| {
                card.as_widget().draw(tree, renderer, theme, style, layout, cursor, viewport);
            };
            if offset == Vector::ZERO {
                paint(renderer);
            } else {
                renderer.with_layer(*viewport, |renderer| {
                    renderer.with_translation(offset, paint);
                });
            }
        }

        let up: Vec<_> = cards.iter().filter(|(_, slot)| raised(slot)).collect();
        let Some(first) = up.first() else {
            return;
        };
        let lifted = board.lifted();
        if lifted > 0.0 {
            renderer.with_layer(*viewport, |renderer| {
                for &(((_, _), layout), slot) in cards.iter().filter(|(_, slot)| !raised(slot)) {
                    let bounds = layout.bounds() + board.offset(slot);
                    let border = border::rounded(self.corner);
                    renderer.fill_quad(
                        renderer::Quad { bounds, border, ..renderer::Quad::default() },
                        Color { a: DIM * lifted, ..Color::BLACK },
                    );
                }
            });
        }
        // Grown or shrunk about its own middle, wherever it is.
        let offset = board.offset(first.1);
        let Some(whole) = around(up.iter().map(|((_, layout), _)| layout.bounds())) else {
            return;
        };
        let (scale, centre) = (board.scale(), whole.center());
        let place = Transformation::translate(
            centre.x * (1.0 - scale) + offset.x,
            centre.y * (1.0 - scale) + offset.y,
        ) * Transformation::scale(scale);
        let corner: border::Radius = self.corner.into();
        let clear = Color::TRANSPARENT;

        if lifted > 0.0 {
            // A glow underneath.
            renderer.with_layer(*viewport, |renderer| {
                renderer.with_transformation(place, |renderer| {
                    for ((_, layout), _) in &up {
                        renderer.fill_quad(
                            renderer::Quad {
                                bounds: layout.bounds(),
                                border: border::rounded(corner),
                                shadow: Shadow {
                                    color: Color { a: 0.8 * lifted, ..self.accent },
                                    offset: Vector::ZERO,
                                    blur_radius: 12.0,
                                },
                                ..renderer::Quad::default()
                            },
                            Color { a: lifted, ..Color::BLACK },
                        );
                    }
                });
            });
        }
        renderer.with_layer(*viewport, |renderer| {
            renderer.with_transformation(place, |renderer| {
                for (((card, tree), layout), _) in &up {
                    card.as_widget().draw(tree, renderer, theme, style, *layout, cursor, viewport);
                }
            });
        });
        if lifted > 0.0 {
            renderer.with_layer(*viewport, |renderer| {
                renderer.with_transformation(place, |renderer| {
                    for ((_, layout), _) in &up {
                        renderer.fill_quad(
                            renderer::Quad {
                                bounds: layout.bounds(),
                                border: Border {
                                    color: Color { a: lifted, ..self.accent },
                                    width: self.outline,
                                    radius: corner,
                                },
                                ..renderer::Quad::default()
                            },
                            clear,
                        );
                    }
                });
            });
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        if tree.state.downcast_ref::<State>().board.carrying() {
            return mouse::Interaction::Grabbing;
        }
        self.cards
            .iter()
            .zip(&tree.children)
            .zip(layout.children())
            .map(|((card, tree), layout)| {
                card.as_widget().mouse_interaction(tree, layout, cursor, viewport, renderer)
            })
            .max()
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A strip of cards 88 wide, stacked 4 apart.
    fn column(cards: &[(Card, f32)]) -> Vec<Slot> {
        let mut y = 0.0;
        cards
            .iter()
            .map(|&(card, height)| {
                let at = Rectangle::new(Point::new(0.0, y), Size::new(88.0, height));
                y += height + 4.0;
                Slot { key: (card, 0), at }
            })
            .collect()
    }

    /// Frames a sixtieth of a second apart, until nothing moves.
    fn run(board: &mut Board, now: &mut Instant, slots: &[Slot]) -> usize {
        for frames in 1..600 {
            *now += Duration::from_millis(16);
            if !board.frame(*now, slots, true).0 {
                return frames;
            }
        }
        panic!("never came to rest");
    }

    const THREE: [(Card, f32); 3] = [(Card::Cpu, 80.0), (Card::Gpu, 80.0), (Card::Ram, 80.0)];

    #[test]
    fn a_short_press_is_a_click_and_leaves_nothing_moving() {
        let (slots, mut board, mut now) = (column(&THREE), Board::default(), Instant::now());
        assert!(board.press(Point::new(40.0, 40.0), &slots));
        board.frame(now, &slots, true);
        now += Duration::from_millis(100);
        board.frame(now, &slots, true);
        assert_eq!(board.release(), Some(Card::Cpu));
        run(&mut board, &mut now, &slots);
        assert!(!board.active());
        assert!(!board.press(Point::new(40.0, 400.0), &slots), "not on a card");
    }

    #[test]
    fn a_held_card_lifts_follows_and_settles_where_it_is_dropped() {
        let (mut slots, mut board, mut now) = (column(&THREE), Board::default(), Instant::now());
        board.press(Point::new(40.0, 40.0), &slots);
        let start = now;
        let mut sizes = Vec::new();
        while !board.carrying() {
            board.frame(now, &slots, true);
            sizes.push(board.scale());
            now += Duration::from_millis(16);
            assert!(now - start < Duration::from_millis(400));
        }
        assert!(sizes.iter().any(|size| *size < 0.97), "gives before lifting: {sizes:?}");
        run(&mut board, &mut now, &slots);
        assert!((board.scale() - 1.06).abs() < 0.001);
        assert_eq!(board.lifted(), 1.0);

        // It goes where the pointer goes, and only along the strip.
        assert_eq!(board.moved(Point::new(70.0, 60.0), &slots, true), None);
        board.frame(now, &slots, true);
        assert_eq!(board.offset(&slots[0]), Vector::new(0.0, 20.0));

        // Past the middle of the next card, once.
        let asked = board.moved(Point::new(40.0, 90.0), &slots, true);
        assert_eq!(asked, Some((Card::Cpu, Card::Gpu)));
        assert_eq!(board.moved(Point::new(40.0, 91.0), &slots, true), None);
        slots = column(&[(Card::Gpu, 80.0), (Card::Cpu, 80.0), (Card::Ram, 80.0)]);
        assert_eq!(board.moved(Point::new(40.0, 92.0), &slots, true), None, "stays put");

        // The card that made way starts where it was and glides up.
        let gpu = slots[0];
        assert_eq!(board.offset(&gpu).y, 84.0);
        now += Duration::from_millis(16);
        board.frame(now, &slots, true);
        now += Duration::from_millis(16);
        board.frame(now, &slots, true);
        let part = board.offset(&gpu).y;
        assert!(part > 1.0 && part < 84.0, "half way: {part}");
        assert!(run(&mut board, &mut now, &slots) < 30, "snappy");
        assert_eq!(board.offset(&gpu), Vector::ZERO);

        // Let go: no click, and it glides the last stretch into its slot.
        assert_eq!(board.release(), None);
        let cpu = slots[1];
        assert!(board.offset(&cpu).y != 0.0);
        assert!(run(&mut board, &mut now, &slots) < 30);
        assert!(!board.active());
        assert_eq!(board.scale(), 1.0);
    }

    #[test]
    fn a_fast_drag_passes_each_card_in_turn() {
        let (mut slots, mut board, mut now) = (column(&THREE), Board::default(), Instant::now());
        board.press(Point::new(40.0, 40.0), &slots);
        board.frame(now, &slots, true);
        now += HOLD;
        board.frame(now, &slots, true);
        let mut order = vec![Card::Cpu, Card::Gpu, Card::Ram];
        let mut asked = board.moved(Point::new(40.0, 500.0), &slots, true);
        while let Some((card, onto)) = asked {
            let at = |wanted| order.iter().position(|c| *c == wanted).unwrap();
            let (from, to) = (at(card), at(onto));
            let card = order.remove(from);
            order.insert(to, card);
            slots = column(&order.iter().map(|&c| (c, 80.0)).collect::<Vec<_>>());
            now += Duration::from_millis(16);
            asked = board.frame(now, &slots, true).1;
        }
        assert_eq!(order, [Card::Gpu, Card::Ram, Card::Cpu]);
    }

    #[test]
    fn leaving_a_card_early_is_neither_click_nor_drag() {
        let (slots, mut board, now) = (column(&THREE), Board::default(), Instant::now());
        board.press(Point::new(40.0, 40.0), &slots);
        board.frame(now, &slots, true);
        board.moved(Point::new(40.0, 120.0), &slots, true);
        board.frame(now + HOLD, &slots, true);
        assert!(!board.carrying());
        assert_eq!(board.release(), None);
    }
}
