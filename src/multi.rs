//! Controlling several laptops from a saved layout (D-78 to D-82): the parts of `gremlan control`
//! that need no OS. Placing the laptops that answered, reading a layout address, and working out
//! which laptop a typed command is for.

use input_capture::crossing::Rect;
use input_capture::layout::{Layout, LayoutError, ScreenId, PC};

use crate::settings::Placement;

/// Place each laptop that connected, in layout order. `sizes[i]` is placement `i`'s screen size,
/// `None` if it didn't connect. Returns the layout and, for each placement, its screen or why it
/// was left out (the others are still placed: one laptop's trouble doesn't stop the rest).
pub fn place(
    pc: Rect,
    placements: &[Placement],
    sizes: &[Option<(u32, u32)>],
) -> Result<(Layout, Vec<Result<ScreenId, String>>), String> {
    let mut layout = Layout::new(pc).ok_or("this PC's desktop size can't be right")?;
    let mut placed: Vec<Result<ScreenId, String>> = Vec::new();
    for (i, placement) in placements.iter().enumerate() {
        let result = place_one(
            &layout,
            placements,
            &placed,
            placement,
            sizes.get(i).copied().flatten(),
        )
        .and_then(|rect| {
            layout.add(rect).map_err(|error| match error {
                LayoutError::Overlaps(PC) => "it would cover part of this PC's screen".into(),
                LayoutError::Overlaps(other) => {
                    format!(
                        "it would cover part of {}",
                        screen_name(placements, &placed, other)
                    )
                }
                LayoutError::Implausible => "its screen size can't be right".into(),
                LayoutError::TooMany => "too many laptops".into(),
            })
        });
        placed.push(result);
    }
    Ok((layout, placed))
}

fn place_one(
    layout: &Layout,
    placements: &[Placement],
    placed: &[Result<ScreenId, String>],
    placement: &Placement,
    size: Option<(u32, u32)>,
) -> Result<Rect, String> {
    let (width, height) = size.ok_or("it didn't connect")?;
    let of = match &placement.of {
        None => PC,
        Some(name) => {
            // `parse_layout` made sure it is an earlier entry.
            let index = placements.iter().position(|p| &p.name == name);
            match index.and_then(|i| placed.get(i)) {
                Some(Ok(screen)) => *screen,
                _ => return Err(format!("it sits beside {name}, which isn't placed")),
            }
        }
    };
    let side = |n: u32| i32::try_from(n).map_err(|_| "its screen size can't be right".to_owned());
    layout
        .beside(
            of,
            placement.side,
            placement.shift,
            side(width)?,
            side(height)?,
        )
        .ok_or_else(|| "its screen size can't be right".into())
}

/// The layout name of a placed screen.
fn screen_name(
    placements: &[Placement],
    placed: &[Result<ScreenId, String>],
    screen: ScreenId,
) -> String {
    placed
        .iter()
        .position(|p| p == &Ok(screen))
        .and_then(|i| placements.get(i))
        .map_or_else(|| format!("screen {screen}"), |p| p.name.clone())
}

/// A layout address (`host` or `host:port`) as host and port. gremLAN connects over IPv4, so an
/// IPv6 address (with brackets or more than one colon) is refused, never half-read.
pub fn split_address(address: &str, default_port: u16) -> Result<(&str, u16), String> {
    if address.contains('[') || address.matches(':').count() > 1 {
        return Err(format!(
            "{address}: gremLAN connects over IPv4; give an IPv4 address or a host name"
        ));
    }
    match address.split_once(':') {
        None => Ok((address, default_port)),
        Some((host, port)) => match port.parse::<u16>() {
            Ok(port) if port != 0 && !host.is_empty() => Ok((host, port)),
            _ => Err(format!(
                "{address}: give host:port with a port from 1 to 65535"
            )),
        },
    }
}

/// Which laptop a typed command is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    One(ScreenId),
    /// every laptop (D-82)
    All,
}

/// D-81 and D-82: a command may start with a laptop's layout name, or `all`. Without one it is
/// for `here`, the laptop the pointer is on or was last on; if there is none, it is refused with
/// the names to choose from. `laptops` are the connected ones, by screen. Returns the target and
/// the command without the name.
pub fn target<'a>(
    line: &'a str,
    laptops: &[(ScreenId, &str)],
    here: Option<ScreenId>,
) -> Result<(Target, &'a str), String> {
    let line = line.trim();
    let (first, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
    let rest = rest.trim();
    let named = if first == "all" {
        Some(Target::All)
    } else {
        laptops
            .iter()
            .find(|(_, name)| *name == first)
            .map(|(screen, _)| Target::One(*screen))
    };
    match named {
        Some(_) if rest.is_empty() => Err(format!("{first} what? Give a command after the name")),
        Some(target) => Ok((target, rest)),
        None => match here {
            Some(screen) => Ok((Target::One(screen), line)),
            None => {
                let names: Vec<&str> = laptops.iter().map(|(_, name)| *name).collect();
                Err(format!(
                    "the pointer hasn't been on a laptop yet: start the command with {} or all",
                    names.join(", ")
                ))
            }
        },
    }
}
