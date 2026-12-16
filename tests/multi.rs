//! Controlling several laptops (D-78 to D-82): placing those that answered, layout addresses,
//! and which laptop a typed command is for.

use gremlan::multi::{place, split_address, target, Target};
use gremlan::settings::parse_layout;
use input_capture::crossing::Rect;

fn rect(left: i32, top: i32, width: i32, height: i32) -> Rect {
    Rect {
        left,
        top,
        right: left + width,
        bottom: top + height,
    }
}

const PC_DESKTOP: Rect = Rect {
    left: 0,
    top: 0,
    right: 1920,
    bottom: 1080,
};

#[test]
fn every_laptop_that_connected_is_placed_beside_its_screen() {
    let layout =
        parse_layout("a@192.0.2.11 right +200; b@192.0.2.12 right of a; c@192.0.2.13 below")
            .unwrap();
    let sizes = [Some((1366, 768)), Some((1280, 800)), Some((1920, 1200))];
    let (placed, results) = place(PC_DESKTOP, &layout, &sizes).unwrap();
    assert_eq!(results, vec![Ok(1), Ok(2), Ok(3)]);
    assert_eq!(placed.rect(1), Some(rect(1920, 200, 1366, 768)));
    assert_eq!(placed.rect(2), Some(rect(3286, 200, 1280, 800)));
    assert_eq!(placed.rect(3), Some(rect(0, 1080, 1920, 1200)));
}

/// Deny, one at a time: a laptop that didn't connect, one beside it, and one that would overlap
/// are left out with the reason; the rest are still placed.
#[test]
fn a_laptop_that_cant_be_placed_is_left_out_and_the_rest_still_are() {
    let layout = parse_layout(
        "a@192.0.2.11 right; b@192.0.2.12 right of a; c@192.0.2.13 below; d@192.0.2.14 below -100",
    )
    .unwrap();
    let sizes = [
        None,
        Some((1280, 800)),
        Some((1920, 1200)),
        Some((800, 600)),
    ];
    let (placed, results) = place(PC_DESKTOP, &layout, &sizes).unwrap();
    assert!(results[0].as_ref().unwrap_err().contains("didn't connect"));
    assert!(results[1].as_ref().unwrap_err().contains("beside a"));
    assert_eq!(results[2], Ok(1));
    let overlap = results[3].as_ref().unwrap_err();
    assert!(overlap.contains("cover part of c"), "{overlap}");
    assert_eq!(placed.screens().len(), 2);
    // A laptop reporting a size that can't be real.
    let one = parse_layout("a@192.0.2.11 right").unwrap();
    let (_, results) = place(PC_DESKTOP, &one, &[Some((u32::MAX, 768))]).unwrap();
    assert!(results[0].is_err());
}

#[test]
fn a_layout_address_may_give_a_port() {
    assert_eq!(split_address("192.0.2.11", 4250), Ok(("192.0.2.11", 4250)));
    assert_eq!(
        split_address("laptop-a.local:4251", 4250),
        Ok(("laptop-a.local", 4251))
    );
    for bad in [
        "192.0.2.11:",
        "192.0.2.11:0",
        "192.0.2.11:70000",
        ":4251",
        "[::1]:4250",
        "::1",
    ] {
        assert!(split_address(bad, 4250).is_err(), "{bad}");
    }
}

const LAPTOPS: [(usize, &str); 2] = [(1, "laptop-a"), (2, "laptop-b")];

/// D-81: a name first picks that laptop; `all` picks every one (D-82).
#[test]
fn a_command_may_name_its_laptop_or_all() {
    assert_eq!(
        target("laptop-b ls docs", &LAPTOPS, Some(1)),
        Ok((Target::One(2), "ls docs"))
    );
    assert_eq!(
        target("all send", &LAPTOPS, None),
        Ok((Target::All, "send"))
    );
    assert_eq!(
        target("  laptop-a   get ", &LAPTOPS, None),
        Ok((Target::One(1), "get"))
    );
}

/// D-81: without a name, the laptop the pointer is on or was last on.
#[test]
fn without_a_name_a_command_is_for_the_pointers_laptop() {
    assert_eq!(
        target("ls docs", &LAPTOPS, Some(2)),
        Ok((Target::One(2), "ls docs"))
    );
    // Names match exactly: `Laptop-A` is not `laptop-a`, so it is a command for `here`.
    assert_eq!(
        target("Laptop-A get", &LAPTOPS, Some(1)),
        Ok((Target::One(1), "Laptop-A get"))
    );
}

/// Deny: never a guess when there is nothing to go on.
#[test]
fn a_command_with_no_laptop_to_go_to_is_refused() {
    let error = target("send", &LAPTOPS, None).unwrap_err();
    assert!(error.contains("laptop-a, laptop-b or all"), "{error}");
    assert!(
        target("laptop-a", &LAPTOPS, Some(1)).is_err(),
        "a name with no command"
    );
    assert!(target("all", &LAPTOPS, Some(1)).is_err());
}
