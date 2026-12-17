use super::*;
use crate::team::Step;
use egui::{CentralPanel, Context, Event, Frame, RawInput};

struct Fixture {
    ctx: Context,
    canvas: Canvas,
    team: Template,
    catalog: Catalog,
}

impl Fixture {
    fn new(after: Vec<usize>) -> Self {
        let mut fixture = Self {
            ctx: Context::default(),
            canvas: Canvas::default(),
            team: Template {
                steps: vec![
                    Step {
                        role: "Implementação".into(),
                        ..Step::default()
                    },
                    Step {
                        role: "Revisão".into(),
                        after,
                        ..Step::default()
                    },
                ],
                diagram: vec![[512, 512], [759, 512]],
                ..Template::default()
            },
            catalog: Catalog::default(),
        };
        style::load_fonts(&fixture.ctx);
        fixture.frame(vec![]);
        fixture
    }

    fn frame(&mut self, events: Vec<Event>) -> Option<Action> {
        let mut result = None;
        let _ = self.ctx.run(
            RawInput {
                screen_rect: Some(viewport()),
                events,
                ..RawInput::default()
            },
            |ctx| {
                CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                    result =
                        self.canvas
                            .show(ui, &mut self.team, &self.catalog, 0, viewport().height());
                });
            },
        );
        result
    }

    fn rects(&self) -> Vec<Rect> {
        self.canvas
            .view
            .screen_nodes(viewport(), &layout::nodes(&self.team))
    }

    fn press(&mut self, at: Pos2) {
        self.frame(vec![Event::PointerMoved(at)]);
        self.frame(vec![button(at, true)]);
    }

    fn release(&mut self, at: Pos2) -> Option<Action> {
        self.frame(vec![button(at, false)])
    }
}

fn viewport() -> Rect {
    Rect::from_min_size(Pos2::ZERO, vec2(500., 300.))
}

fn button(pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    }
}

#[test]
fn click_selects_card_and_exit_then_destination_connects() {
    let mut fixture = Fixture::new(vec![]);
    let rects = fixture.rects();
    fixture.press(rects[1].center());
    assert!(matches!(
        fixture.release(rects[1].center()),
        Some(Action::Select(1))
    ));
    fixture.press(rects[0].right_center());
    assert!(fixture.release(rects[0].right_center()).is_none());
    fixture.press(rects[1].center());
    assert!(matches!(
        fixture.release(rects[1].center()),
        Some(Action::Connect(0, 1))
    ));
}

#[test]
fn quick_drag_connects_without_intermediate_pointer_frame() {
    let mut fixture = Fixture::new(vec![]);
    let rects = fixture.rects();
    fixture.press(rects[0].right_center());
    let target = rects[1].left_center();
    assert!(matches!(
        fixture.frame(vec![Event::PointerMoved(target), button(target, false)]),
        Some(Action::Connect(0, 1))
    ));
}

#[test]
fn dragging_card_commits_only_on_release() {
    let mut fixture = Fixture::new(vec![]);
    let source = fixture.rects()[0].center();
    let target = source + vec2(-25., 36.);
    fixture.press(source);
    assert!(matches!(
        fixture.frame(vec![Event::PointerMoved(target)]),
        Some(Action::Select(0))
    ));
    assert_eq!(fixture.team.diagram[0], [512, 512]);
    assert!(fixture.release(target).is_none());
    assert_eq!(fixture.team.diagram[0], [487, 548]);
}

#[test]
fn escape_cancels_card_movement_and_click_to_connect() {
    let mut fixture = Fixture::new(vec![]);
    let rects = fixture.rects();
    let initial = fixture.team.diagram.clone();
    let start = rects[0].center();
    let end = start + vec2(40., 31.);
    let escape = Event::Key {
        key: Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    };

    fixture.press(start);
    fixture.frame(vec![Event::PointerMoved(end)]);
    fixture.frame(vec![escape.clone()]);
    fixture.release(end);
    assert_eq!(fixture.team.diagram, initial);

    let exit = rects[0].right_center();
    fixture.press(exit);
    fixture.release(exit);
    fixture.frame(vec![escape]);
    fixture.press(rects[1].center());
    assert!(matches!(
        fixture.release(rects[1].center()),
        Some(Action::Select(1))
    ));
}

#[test]
fn wire_can_be_removed_with_click() {
    let mut fixture = Fixture::new(vec![0]);
    let rects = fixture.rects();
    let wire = rects[0].right_center().lerp(rects[1].left_center(), 0.5);
    fixture.press(wire);
    assert!(matches!(
        fixture.release(wire),
        Some(Action::Disconnect(0, 1))
    ));
}
