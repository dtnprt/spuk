//! The colours of the menus: Monokai, as 24 bit colours.
//!
//! Each value is a list of SGR parameters. Foreground styles leave the
//! background of the line alone.

/// Background of the box.
pub const BACKGROUND: &str = "48;2;39;40;34";
/// Background of the selected row.
pub const HIGHLIGHT: &str = "48;2;73;72;62";

pub const TEXT: &str = "38;2;248;248;242";
pub const STRONG: &str = "1;38;2;248;248;242";
pub const COMMENT: &str = "38;2;117;113;94";
pub const PINK: &str = "1;38;2;249;38;114";
pub const GREEN: &str = "38;2;166;226;46";
pub const YELLOW: &str = "38;2;230;219;116";
pub const ORANGE: &str = "38;2;253;151;31";
pub const PURPLE: &str = "38;2;174;129;255";
pub const CYAN: &str = "38;2;102;217;239";

/// The name of the session the menu was opened in.
pub const CURRENT: &str = "1;38;2;166;226;46";

/// The selected button.
pub const BUTTON: &str = "1;38;2;39;40;34;48;2;166;226;46";
/// The selected button if it destroys something.
pub const DANGER: &str = "1;38;2;248;248;242;48;2;249;38;114";

/// The background the terminal has anyway, transparent or not.
pub const TERMINAL: &str = "49";

/// Switches to `style` on top of `background`. Styles with a background of
/// their own keep it.
///
/// Two sequences, because Konsole only evaluates 16 parameters per sequence.
pub fn paint(background: &str, style: &str) -> String {
    format!("\x1b[0;{background}m\x1b[{style}m")
}
