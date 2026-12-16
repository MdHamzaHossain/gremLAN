//! Where several screens sit (D-78): the PC's desktop and each laptop's screen, placed in one
//! plane measured in the PC's desktop pixels, and which screen the pointer reaches when it leaves
//! one through an edge.
//!
//! Plain logic with no OS calls, so it is tested everywhere. Screens never overlap, and the
//! pointer only crosses where two edges touch exactly: a screen whose edges touch nothing can't
//! be reached, and `reachable` says so rather than guessing a way there.

use gremlan_proto::Edge;

use crate::crossing::{Rect, MAX_SCREEN_OFFSET};

/// A screen in the layout. `PC` (0) is this machine's desktop; laptops follow in the order they
/// were added.
pub type ScreenId = usize;

/// This machine's own desktop.
pub const PC: ScreenId = 0;

/// Most laptops in one layout. Each is a connection, a grant and a thread on the PC; more than
/// this is a mistake in the settings, not a desk.
pub const MAX_LAPTOPS: usize = 16;

/// Why a screen can't be placed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LayoutError {
    /// smaller than 2 pixels, larger than `MAX_SCREEN_SIDE`, or placed absurdly far away
    Implausible,
    /// it would cover part of this screen
    Overlaps(ScreenId),
    /// already `MAX_LAPTOPS` laptops
    TooMany,
}

/// The screens and where they are.
#[derive(Debug, Clone)]
pub struct Layout {
    screens: Vec<Rect>,
}

impl Layout {
    /// A layout with only this machine's desktop. `None` if it can't be real.
    pub fn new(pc: Rect) -> Option<Self> {
        pc.is_plausible().then(|| Self { screens: vec![pc] })
    }

    /// Place a laptop's screen. Refused if it overlaps any screen already placed.
    pub fn add(&mut self, rect: Rect) -> Result<ScreenId, LayoutError> {
        if self.screens.len() > MAX_LAPTOPS {
            return Err(LayoutError::TooMany);
        }
        if !rect.is_plausible() {
            return Err(LayoutError::Implausible);
        }
        if let Some(other) = self
            .screens
            .iter()
            .position(|placed| overlap(*placed, rect))
        {
            return Err(LayoutError::Overlaps(other));
        }
        self.screens.push(rect);
        Ok(self.screens.len() - 1)
    }

    /// Where a `width` x `height` screen goes beside `of` (D-80): on its `side`, lined up with its
    /// top (left and right) or left (above and below), then moved `shift` pixels along that edge.
    /// Not placed: `add` it, which refuses an overlap.
    pub fn beside(
        &self,
        of: ScreenId,
        side: Edge,
        shift: i32,
        width: i32,
        height: i32,
    ) -> Option<Rect> {
        let of = self.rect(of)?;
        // Every term is bounded (screens by `is_plausible`, the caller's numbers by the check
        // below), so none of these sums can overflow.
        let bounded = |n: i32| (-MAX_SCREEN_OFFSET..=MAX_SCREEN_OFFSET).contains(&n);
        if !bounded(shift) || !bounded(width) || !bounded(height) {
            return None;
        }
        let (left, top) = match side {
            Edge::Right => (of.right, of.top + shift),
            Edge::Left => (of.left - width, of.top + shift),
            Edge::Bottom => (of.left + shift, of.bottom),
            Edge::Top => (of.left + shift, of.top - height),
        };
        Some(Rect {
            left,
            top,
            right: left + width,
            bottom: top + height,
        })
    }

    /// Every screen, `PC` first.
    pub fn screens(&self) -> &[Rect] {
        &self.screens
    }

    pub fn rect(&self, id: ScreenId) -> Option<Rect> {
        self.screens.get(id).copied()
    }

    /// The screen reached by leaving `from` through `edge` at `along` (y for left and right
    /// edges, x for top and bottom): the one whose opposite edge lies exactly on that edge and
    /// covers `along`, which must be on `from`'s edge. At most one can, since screens don't overlap.
    pub fn neighbour(&self, from: ScreenId, edge: Edge, along: i32) -> Option<ScreenId> {
        let here = self.rect(from)?;
        // The point must be on this screen's own edge first: past its corner there is no edge.
        let on_edge = match edge {
            Edge::Left | Edge::Right => (here.top..here.bottom).contains(&along),
            Edge::Top | Edge::Bottom => (here.left..here.right).contains(&along),
        };
        if !on_edge {
            return None;
        }
        self.screens.iter().enumerate().find_map(|(id, there)| {
            let touches = match edge {
                Edge::Right => there.left == here.right,
                Edge::Left => there.right == here.left,
                Edge::Bottom => there.top == here.bottom,
                Edge::Top => there.bottom == here.top,
            };
            let covers = match edge {
                Edge::Left | Edge::Right => (there.top..there.bottom).contains(&along),
                Edge::Top | Edge::Bottom => (there.left..there.right).contains(&along),
            };
            (id != from && touches && covers).then_some(id)
        })
    }

    /// The screens that share some length of edge with `id` (touching at a corner only doesn't
    /// count: the pointer can't cross there).
    pub fn touching(&self, id: ScreenId) -> Vec<ScreenId> {
        let Some(here) = self.rect(id) else {
            return Vec::new();
        };
        (0..self.screens.len())
            .filter(|&other| other != id && share_edge(here, self.screens[other]))
            .collect()
    }

    /// For each screen, whether the pointer can get there from the PC by crossing edges (through
    /// other laptops too). The hotkeys still reach every screen; this is for warning about a
    /// layout where an edge leads nowhere.
    pub fn reachable(&self) -> Vec<bool> {
        let mut seen = vec![false; self.screens.len()];
        let mut todo = vec![PC];
        seen[PC] = true;
        while let Some(id) = todo.pop() {
            for next in self.touching(id) {
                if !seen[next] {
                    seen[next] = true;
                    todo.push(next);
                }
            }
        }
        seen
    }
}

/// Whether two screens cover some pixel in common.
fn overlap(a: Rect, b: Rect) -> bool {
    a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom
}

/// Whether two screens meet along an edge for at least one pixel.
fn share_edge(a: Rect, b: Rect) -> bool {
    let rows = a.top < b.bottom && b.top < a.bottom;
    let columns = a.left < b.right && b.left < a.right;
    (rows && (a.right == b.left || b.right == a.left))
        || (columns && (a.bottom == b.top || b.bottom == a.top))
}
