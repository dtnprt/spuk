//! Die Farben der Menüs: Monokai, als 24-Bit-Farben.
//!
//! Jeder Wert ist eine Liste von SGR-Parametern. Vordergrundstile lassen den
//! Hintergrund der Zeile unberührt.

/// Hintergrund des Kastens.
pub const BACKGROUND: &str = "48;2;39;40;34";
/// Hintergrund der gewählten Zeile.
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

/// Der gewählte Knopf.
pub const BUTTON: &str = "1;38;2;39;40;34;48;2;166;226;46";
/// Der gewählte Knopf, wenn er etwas zerstört.
pub const DANGER: &str = "1;38;2;248;248;242;48;2;249;38;114";

/// Schaltet auf `style` vor dem Hintergrund `background` um. Stile mit eigenem
/// Hintergrund behalten ihn.
///
/// Zwei Sequenzen, weil Konsole je Sequenz nur 16 Parameter auswertet.
pub fn paint(background: &str, style: &str) -> String {
    format!("\x1b[0;{background}m\x1b[{style}m")
}
