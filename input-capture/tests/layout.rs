//! The multi-screen layout (D-78): placing screens, refusing overlaps, and which screen an edge
//! leads to.

use gremlan_proto::Edge;
use input_capture::crossing::Rect;
use input_capture::layout::{Layout, LayoutError, MAX_LAPTOPS, PC};

fn rect(left: i32, top: i32, width: i32, height: i32) -> Rect {
    Rect {
        left,
        top,
        right: left + width,
        bottom: top + height,
    }
}

/// The PC's 1920x1080 desktop with laptop A on its right (lower, shorter) and laptop B right of A.
fn desk() -> (Layout, usize, usize) {
    let mut layout = Layout::new(rect(0, 0, 1920, 1080)).unwrap();
    let a = layout.add(rect(1920, 200, 1366, 768)).unwrap();
    let b = layout.add(rect(3286, 0, 1280, 800)).unwrap();
    (layout, a, b)
}

#[test]
fn an_edge_leads_to_the_screen_touching_it_there() {
    let (layout, a, b) = desk();
    assert_eq!(layout.neighbour(PC, Edge::Right, 500), Some(a));
    assert_eq!(layout.neighbour(a, Edge::Right, 500), Some(b));
    assert_eq!(layout.neighbour(a, Edge::Left, 500), Some(PC));
    assert_eq!(layout.neighbour(b, Edge::Left, 500), Some(a));
}

/// Deny: where no screen touches, the edge is a wall, however close a screen is.
#[test]
fn an_edge_with_nothing_touching_it_leads_nowhere() {
    let (layout, a, b) = desk();
    // A starts at y 200: the PC's right edge above it touches nothing.
    assert_eq!(layout.neighbour(PC, Edge::Right, 199), None);
    assert_eq!(layout.neighbour(PC, Edge::Right, 200), Some(a));
    // A ends at y 968 (exclusive).
    assert_eq!(layout.neighbour(PC, Edge::Right, 967), Some(a));
    assert_eq!(layout.neighbour(PC, Edge::Right, 968), None);
    assert_eq!(layout.neighbour(PC, Edge::Left, 500), None);
    assert_eq!(layout.neighbour(PC, Edge::Top, 500), None);
    assert_eq!(layout.neighbour(b, Edge::Right, 100), None);
    // A gap of one pixel is not touching.
    let mut gap = Layout::new(rect(0, 0, 1920, 1080)).unwrap();
    gap.add(rect(1921, 0, 1366, 768)).unwrap();
    assert_eq!(gap.neighbour(PC, Edge::Right, 100), None);
    assert_eq!(gap.reachable(), vec![true, false]);
}

#[test]
fn screens_may_not_overlap() {
    let (mut layout, a, _) = desk();
    assert_eq!(
        layout.add(rect(1900, 0, 100, 100)),
        Err(LayoutError::Overlaps(PC))
    );
    assert_eq!(
        layout.add(rect(2000, 900, 100, 100)),
        Err(LayoutError::Overlaps(a))
    );
    // Touching is fine: below the PC.
    assert!(layout.add(rect(0, 1080, 1280, 800)).is_ok());
}

#[test]
fn implausible_screens_and_too_many_are_refused() {
    assert!(Layout::new(rect(0, 0, 1, 1080)).is_none());
    let mut layout = Layout::new(rect(0, 0, 1920, 1080)).unwrap();
    assert_eq!(
        layout.add(rect(1920, 0, 0, 768)),
        Err(LayoutError::Implausible)
    );
    assert_eq!(
        layout.add(rect(1920, 0, 100_000, 768)),
        Err(LayoutError::Implausible)
    );
    for n in 0..MAX_LAPTOPS as i32 {
        layout.add(rect(1920 + n * 100, 0, 100, 100)).unwrap();
    }
    assert_eq!(
        layout.add(rect(0, 1080, 100, 100)),
        Err(LayoutError::TooMany)
    );
}

/// Touching at a corner only can't be crossed, so it doesn't count as touching.
#[test]
fn corners_are_not_edges() {
    let mut layout = Layout::new(rect(0, 0, 1920, 1080)).unwrap();
    let corner = layout.add(rect(1920, 1080, 800, 600)).unwrap();
    assert!(layout.touching(PC).is_empty());
    assert_eq!(layout.reachable(), vec![true, false]);
    assert_eq!(layout.neighbour(PC, Edge::Right, 1080), None);
    assert_eq!(layout.neighbour(PC, Edge::Bottom, 1920), None);
    let _ = corner;
}

/// Reachable through another laptop counts; an island doesn't.
#[test]
fn reachable_follows_chains_of_touching_screens() {
    let (mut layout, a, b) = desk();
    let island = layout.add(rect(-3000, -3000, 800, 600)).unwrap();
    assert_eq!(layout.touching(a), vec![PC, b]);
    let reach = layout.reachable();
    assert!(reach[PC] && reach[a] && reach[b]);
    assert!(!reach[island]);
}

/// D-80: beside a screen, lined up with its top or left, then shifted along the edge; what
/// `beside` gives touches, so the edge crosses.
#[test]
fn beside_places_a_screen_touching_the_side_named() {
    let mut layout = Layout::new(rect(0, 0, 1920, 1080)).unwrap();
    let right = layout.beside(PC, Edge::Right, 200, 1366, 768).unwrap();
    assert_eq!(right, rect(1920, 200, 1366, 768));
    let a = layout.add(right).unwrap();
    assert_eq!(layout.neighbour(PC, Edge::Right, 500), Some(a));
    assert_eq!(
        layout.beside(a, Edge::Right, 0, 1280, 800),
        Some(rect(3286, 200, 1280, 800))
    );
    assert_eq!(
        layout.beside(PC, Edge::Left, -100, 1280, 800),
        Some(rect(-1280, -100, 1280, 800))
    );
    assert_eq!(
        layout.beside(PC, Edge::Top, 0, 1280, 800),
        Some(rect(0, -800, 1280, 800))
    );
    assert_eq!(
        layout.beside(PC, Edge::Bottom, 300, 1280, 800),
        Some(rect(300, 1080, 1280, 800))
    );
    // Deny: an unknown screen, or numbers that could overflow.
    assert_eq!(layout.beside(9, Edge::Right, 0, 1280, 800), None);
    assert_eq!(layout.beside(PC, Edge::Right, i32::MAX, 1280, 800), None);
    assert_eq!(layout.beside(PC, Edge::Left, 0, i32::MIN, 800), None);
}
