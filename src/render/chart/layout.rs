//! The two layouts a chart is drawn in: `wide` (800 × 400, the reader on a
//! desktop, shares, PDFs, feeds) and `narrow` (400 × 340 for phones: drawn at
//! half the width, so its labels are about twice as large on screen, with
//! fewer ticks, shorter dates and a legend cut to fit).

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// Which drawing of a chart: the SPA shows `narrow` below 640 px.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ChartLayout {
    #[default]
    Wide,
    Narrow,
}

/// The measures of a layout (px of the SVG's own coordinates).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Dims {
    pub w: f64,
    pub h: f64,
    /// Axis labels, legend, "No data".
    pub font: f64,
    pub title_font: f64,
    pub credit_font: f64,
    /// The title's band above the plot.
    pub title_h: f64,
    /// The plot's left margin, and its right one with a right axis.
    pub axis_margin: f64,
    /// The plot's right margin without a right axis.
    pub edge_margin: f64,
    /// Under the plot: the time labels' band, a legend row, a credit row.
    pub time_band: f64,
    pub legend_row: f64,
    pub credit_row: f64,
    /// About this many value steps, at most this many time ticks.
    pub value_ticks: u32,
    pub time_ticks: u32,
    /// Time labels without the year where the step allows (`%m-%d`, `%H:%M`).
    pub short_dates: bool,
    /// A legend / credit character's rough width (no font metrics here).
    pub legend_char: f64,
    pub credit_char: f64,
    /// Legend labels and credits longer than this are cut with an ellipsis
    /// (`None`: never — the wide drawing has room).
    pub max_label: Option<usize>,
    pub max_credit: Option<usize>,
}

const WIDE: Dims = Dims {
    w: 800.0,
    h: 400.0,
    font: 12.0,
    title_font: 15.0,
    credit_font: 11.0,
    title_h: 28.0,
    axis_margin: 64.0,
    edge_margin: 20.0,
    time_band: 32.0,
    legend_row: 20.0,
    credit_row: 16.0,
    value_ticks: 5,
    time_ticks: 7,
    short_dates: false,
    legend_char: 7.0,
    credit_char: 6.5,
    max_label: None,
    max_credit: None,
};

const NARROW: Dims = Dims {
    w: 400.0,
    h: 340.0,
    font: 14.0,
    title_font: 16.0,
    credit_font: 12.0,
    title_h: 30.0,
    // A 7-character tick label (`25.1250`) at 14 px, and its 6 px gap.
    axis_margin: 62.0,
    edge_margin: 14.0,
    time_band: 36.0,
    legend_row: 22.0,
    credit_row: 18.0,
    value_ticks: 4,
    time_ticks: 4,
    short_dates: true,
    legend_char: 8.2,
    credit_char: 7.0,
    // (400 − 2 × 16 − the swatch's 28) / 8.2 and (400 − 32) / 7.
    max_label: Some(40),
    max_credit: Some(50),
};

impl ChartLayout {
    pub fn dims(self) -> &'static Dims {
        match self {
            Self::Wide => &WIDE,
            Self::Narrow => &NARROW,
        }
    }
}

/// `text` cut to `max` characters with an ellipsis (as is under it).
pub fn clip(text: &str, max: Option<usize>) -> String {
    match max {
        Some(m) if text.chars().count() > m => {
            let mut out: String = text.chars().take(m.saturating_sub(1)).collect();
            out.push('…');
            out
        }
        _ => text.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn narrow_is_half_as_wide_with_larger_labels() {
        let (w, n) = (ChartLayout::Wide.dims(), ChartLayout::Narrow.dims());
        assert_eq!((w.w, n.w), (800.0, 400.0));
        // Scaled to a phone's ~330 px, the narrow labels stay legible (≥ 11 px).
        assert!(n.font * 330.0 / n.w >= 11.0);
        assert!(n.value_ticks < w.value_ticks && n.time_ticks < w.time_ticks);
        assert_eq!(ChartLayout::default(), ChartLayout::Wide);
    }

    #[test]
    fn labels_are_clipped_only_when_long() {
        assert_eq!(clip("EUR", Some(3)), "EUR");
        assert_eq!(clip("EURO", Some(3)), "EU…");
        assert_eq!(clip("Česká národní banka", Some(6)), "Česká…");
        assert_eq!(clip("anything", None), "anything");
    }
}
