//! Which part of a drawing is on screen, and how large. The numbers are the panel's, so a flow is moved about here as
//! it is there.

use delurio_desktop_layout::{Point, Rect};

/// The least a person zooms out to. A flow that fits only from further away is still shown whole when that is asked.
const LEAST: f64 = 0.1;
const MOST: f64 = 3.;
/// How much one press of a key or a button zooms.
pub const STEP: f64 = 1.25;
/// How far one press of an arrow moves the drawing.
pub const PAN: f64 = 80.;
/// The room left around a drawing that is fitted.
const MARGIN: f64 = 32.;
/// Under this scale a step's title is too small to read, so a flow that fits only there begins at its start instead.
const READABLE: f64 = 0.75;
/// A small drawing is not blown up further than this when it is fitted.
const FITTED_MOST: f64 = 1.25;
/// How far from the edge a part brought into view is, at least.
const CLEAR: f64 = 24.;

/// A width and a height on screen.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Size {
    /// The width.
    pub width: f64,
    /// The height.
    pub height: f64,
}

/// Where the drawing's corner is on screen, and its scale.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Viewport {
    /// From the left of the view.
    pub x: f64,
    /// From its top.
    pub y: f64,
    /// 1 is the drawing's own size.
    pub scale: f64,
}

impl Default for Viewport {
    fn default() -> Self {
        Self { x: 0., y: 0., scale: 1. }
    }
}

impl Viewport {
    /// The one that shows a whole drawing, in the middle.
    #[must_use]
    pub fn fitted(drawing: Rect, view: Size) -> Self {
        Self::fitted_within(drawing, view, MARGIN)
    }

    /// The same, with this much room around it.
    #[must_use]
    pub fn fitted_within(drawing: Rect, view: Size, margin: f64) -> Self {
        let is_empty = drawing.width <= 0. || drawing.height <= 0. || view.width <= 0. || view.height <= 0.;
        if is_empty {
            return Self::default();
        }
        let across = (view.width - margin * 2.) / drawing.width;
        let down = (view.height - margin * 2.) / drawing.height;
        let scale = across.min(down).min(FITTED_MOST);
        Self { x: 0., y: 0., scale }.centred(middle(drawing), view)
    }

    /// The first view of a drawing: the whole of it where that can be read, else its start, at the top.
    #[must_use]
    pub fn first(drawing: Rect, start: Point, view: Size) -> Self {
        let fitted = Self::fitted(drawing, view);
        if fitted.scale >= READABLE {
            return fitted;
        }
        Self { x: view.width / 2. - start.x, y: MARGIN - start.y, scale: 1. }
    }

    /// Zooms, with what is at this place of the view staying there.
    #[must_use]
    pub fn zoomed(self, by: f64, at: Point) -> Self {
        let scale = (self.scale * by).clamp(LEAST.min(self.scale), MOST);
        let ratio = scale / self.scale;
        Self { x: at.x - (at.x - self.x) * ratio, y: at.y - (at.y - self.y) * ratio, scale }
    }

    /// Moves the drawing by this much of the screen.
    #[must_use]
    pub fn moved(self, across: f64, down: f64) -> Self {
        Self { x: self.x + across, y: self.y + down, ..self }
    }

    /// Puts a point of the drawing in the middle of the view.
    #[must_use]
    pub fn centred(self, at: Point, view: Size) -> Self {
        Self { x: view.width / 2. - at.x * self.scale, y: view.height / 2. - at.y * self.scale, ..self }
    }

    /// Moves a part of the drawing to the middle, unless the whole of it is in view.
    #[must_use]
    pub fn revealing(self, part: Rect, view: Size) -> Self {
        let on_screen = self.rect(part);
        let is_inside = on_screen.x >= CLEAR
            && on_screen.y >= CLEAR
            && on_screen.x + on_screen.width <= view.width - CLEAR
            && on_screen.y + on_screen.height <= view.height - CLEAR;
        if is_inside { self } else { self.centred(middle(part), view) }
    }

    /// The same for a part that may be larger than the view: it is zoomed out until it fits, and never in.
    #[must_use]
    pub fn revealing_whole(self, part: Rect, view: Size) -> Self {
        let fitted = Self::fitted(part, view);
        if fitted.scale < self.scale { fitted } else { self.revealing(part, view) }
    }

    /// Where a place of the drawing is on screen.
    #[must_use]
    pub fn rect(self, part: Rect) -> Rect {
        let Point { x, y } = self.point(Point { x: part.x, y: part.y });
        Rect { x, y, width: part.width * self.scale, height: part.height * self.scale }
    }

    /// Where a point of the drawing is on screen.
    #[must_use]
    pub fn point(self, at: Point) -> Point {
        Point { x: at.x * self.scale + self.x, y: at.y * self.scale + self.y }
    }

    /// Which point of the drawing is at this place on screen.
    #[must_use]
    pub fn under(self, at: Point) -> Point {
        Point { x: (at.x - self.x) / self.scale, y: (at.y - self.y) / self.scale }
    }

    /// The part of the drawing that is in view.
    #[must_use]
    pub fn seen(self, view: Size) -> Rect {
        let Point { x, y } = self.under(Point::default());
        Rect { x, y, width: view.width / self.scale, height: view.height / self.scale }
    }
}

fn middle(of: Rect) -> Point {
    Point { x: of.x + of.width / 2., y: of.y + of.height / 2. }
}

/// Whether two places have anything in common.
pub(crate) fn meet(a: Rect, b: Rect) -> bool {
    a.x <= b.x + b.width && b.x <= a.x + a.width && a.y <= b.y + b.height && b.y <= a.y + a.height
}

/// The place that holds all of these.
pub(crate) fn around(all: impl IntoIterator<Item = Rect>) -> Option<Rect> {
    all.into_iter().reduce(|a, b| {
        let (x, y) = (a.x.min(b.x), a.y.min(b.y));
        let (right, bottom) = ((a.x + a.width).max(b.x + b.width), (a.y + a.height).max(b.y + b.height));
        Rect { x, y, width: right - x, height: bottom - y }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const VIEW: Size = Size { width: 1000., height: 600. };

    fn rect(x: f64, y: f64, width: f64, height: f64) -> Rect {
        Rect { x, y, width, height }
    }

    fn is_near(a: Point, b: Point) -> bool {
        (a.x - b.x).abs() < 1e-6 && (a.y - b.y).abs() < 1e-6
    }

    #[test]
    fn a_drawing_that_can_be_read_whole_is_shown_whole_and_another_from_its_start() {
        let small = Viewport::first(rect(0., 0., 400., 300.), Point::default(), VIEW);
        assert!((small.scale - 1.25).abs() < 1e-9);
        assert_eq!(small.rect(rect(0., 0., 400., 300.)), rect(250., 112.5, 500., 375.));

        let large = Viewport::first(rect(0., 0., 4000., 9000.), Point { x: 2100., y: 30. }, VIEW);
        assert_eq!(large, Viewport { x: -1600., y: 2., scale: 1. });
    }

    #[test]
    fn zooming_keeps_what_is_under_the_pointer_and_stays_within_its_bounds() {
        let at = Point { x: 700., y: 90. };
        let mut viewport = Viewport { x: -120., y: 44., scale: 0.8 };
        let under = viewport.under(at);
        for by in [STEP, 1.03, 40., 0.001, 1. / STEP] {
            viewport = viewport.zoomed(by, at);
            assert!((LEAST..=MOST).contains(&viewport.scale), "{viewport:?}");
            assert!(is_near(viewport.under(at), under), "{by}: {viewport:?}");
        }
    }

    #[test]
    fn a_part_is_brought_into_view_once_it_is_not_all_there() {
        let viewport = Viewport::default();
        assert_eq!(viewport.revealing(rect(100., 100., 200., 58.), VIEW), viewport);
        for part in [rect(900., 100., 200., 58.), rect(100., -10., 200., 58.), rect(5000., 7000., 200., 58.)] {
            let there = viewport.revealing(part, VIEW).rect(part);
            assert!(is_near(middle(there), Point { x: 500., y: 300. }), "{part:?}: {there:?}");
        }
        // parts too far from each other for the view are seen from further away
        let far = rect(0., 0., 3000., 200.);
        let seen = viewport.revealing_whole(far, VIEW);
        assert!(seen.scale < 1. && meet(seen.seen(VIEW), rect(2999., 199., 1., 1.)));
        assert!((viewport.revealing_whole(rect(4000., 0., 100., 58.), VIEW).scale - 1.).abs() < 1e-9);
    }

    #[test]
    fn a_flow_of_three_hundred_steps_fits() {
        let drawing = rect(0., 0., 900., 53_000.);
        let fitted = Viewport::fitted(drawing, VIEW);
        let there = fitted.rect(drawing);
        assert!(there.y >= 0. && there.y + there.height <= VIEW.height);
        // from there it is only zoomed in
        assert_eq!(fitted.zoomed(1. / STEP, Point::default()), fitted);
        assert!(fitted.zoomed(STEP, Point::default()).scale > fitted.scale);
    }
}
