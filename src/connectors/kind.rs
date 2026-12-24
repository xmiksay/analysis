//! A connector's kind, provider, transform and the stored / input forms.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use utoipa::ToSchema;

/// The source of a connector.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ConnectorKind {
    /// ČNB daily FX rate of `currency`, per 1 unit.
    CnbFx,
    /// ČNB 2T repo rate, a point per change.
    CnbRepo,
    /// ČNB PRIBOR of `tenor`.
    CnbPribor,
    /// ČSÚ consumer price index (`index`: COICOP code, default `0` = total).
    CsuCpi,
    /// ECB Data Portal series `key`.
    Ecb,
    /// FRED series `id` (key `fred`).
    Fred,
    /// ČNB ARAD `indicator` (key `arad`).
    Arad,
    /// Tiingo end-of-day adjusted OHLCV of `symbol` (key `tiingo`).
    Tiingo,
    /// Twelve Data daily adjusted OHLCV of `symbol` (key `twelvedata`).
    Twelvedata,
}

impl ConnectorKind {
    pub const ALL: [Self; 9] = [
        Self::CnbFx,
        Self::CnbRepo,
        Self::CnbPribor,
        Self::CsuCpi,
        Self::Ecb,
        Self::Fred,
        Self::Arad,
        Self::Tiingo,
        Self::Twelvedata,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::CnbFx => "cnb_fx",
            Self::CnbRepo => "cnb_repo",
            Self::CnbPribor => "cnb_pribor",
            Self::CsuCpi => "csu_cpi",
            Self::Ecb => "ecb",
            Self::Fred => "fred",
            Self::Arad => "arad",
            Self::Tiingo => "tiingo",
            Self::Twelvedata => "twelvedata",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.as_str() == s)
    }

    pub const fn provider(self) -> Provider {
        match self {
            Self::CnbFx | Self::CnbRepo | Self::CnbPribor => Provider::Cnb,
            Self::CsuCpi => Provider::Csu,
            Self::Ecb => Provider::Ecb,
            Self::Fred => Provider::Fred,
            Self::Arad => Provider::Arad,
            Self::Tiingo => Provider::Tiingo,
            Self::Twelvedata => Provider::Twelvedata,
        }
    }
}

/// Who serves a kind: requests are serialized and paced per provider; the
/// keyed ones need the space's API key of that name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Provider {
    Cnb,
    Csu,
    Ecb,
    Fred,
    Arad,
    Tiingo,
    Twelvedata,
}

impl Provider {
    pub const ALL: [Self; 7] = [
        Self::Cnb,
        Self::Csu,
        Self::Ecb,
        Self::Fred,
        Self::Arad,
        Self::Tiingo,
        Self::Twelvedata,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Cnb => "cnb",
            Self::Csu => "csu",
            Self::Ecb => "ecb",
            Self::Fred => "fred",
            Self::Arad => "arad",
            Self::Tiingo => "tiingo",
            Self::Twelvedata => "twelvedata",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.as_str() == s)
    }

    /// Whether its kinds need an API key (named [`Provider::as_str`]).
    pub const fn needs_key(self) -> bool {
        matches!(
            self,
            Self::Fred | Self::Arad | Self::Tiingo | Self::Twelvedata
        )
    }

    /// The kinds it serves.
    pub fn kinds(self) -> Vec<ConnectorKind> {
        ConnectorKind::ALL
            .into_iter()
            .filter(|k| k.provider() == self)
            .collect()
    }

    /// Its place in [`Provider::ALL`].
    pub fn index(self) -> usize {
        Self::ALL.iter().position(|p| *p == self).unwrap_or(0)
    }
}

/// What becomes of the fetched values.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ConnectorTransform {
    /// As published.
    #[default]
    None,
    /// The change in % against the value one year earlier (a monthly series:
    /// the same month); values without such a base are left out.
    YoyPct,
}

impl ConnectorTransform {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::YoyPct => "yoy_pct",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        [Self::None, Self::YoyPct]
            .into_iter()
            .find(|t| t.as_str() == s)
    }
}

/// A validated connector, as stored and read.
#[derive(Clone, Debug, PartialEq, Serialize, ToSchema)]
pub struct Connector {
    pub kind: ConnectorKind,
    /// The kind's parameters, normalized (e.g. `{"currency": "EUR"}`).
    #[schema(value_type = Object)]
    pub params: Map<String, Value>,
    pub transform: ConnectorTransform,
}

impl Connector {
    /// A string parameter (validated on write, so present where required).
    pub fn param(&self, name: &str) -> &str {
        self.params
            .get(name)
            .and_then(Value::as_str)
            .unwrap_or_default()
    }

    /// The fixed credit line of its source (drawn under charts, on the series page).
    pub fn attribution(&self) -> Attribution {
        let (text, url) = match self.kind {
            ConnectorKind::CnbFx | ConnectorKind::CnbRepo | ConnectorKind::CnbPribor => {
                ("Zdroj: ČNB", None)
            }
            ConnectorKind::Arad => ("Zdroj: ČNB ARAD", Some("https://www.cnb.cz/arad/")),
            ConnectorKind::CsuCpi => ("Zdroj: ČSÚ", None),
            ConnectorKind::Ecb => ("Source: ECB statistics", None),
            ConnectorKind::Fred if self.param("id") == "MORTGAGE30US" => (
                "Source: FRED, Federal Reserve Bank of St. Louis; Freddie Mac",
                None,
            ),
            ConnectorKind::Fred => ("Source: FRED, Federal Reserve Bank of St. Louis", None),
            ConnectorKind::Tiingo => ("Source: Tiingo", None),
            ConnectorKind::Twelvedata => ("Source: Twelve Data", None),
        };
        Attribution {
            text: text.to_string(),
            url: url.map(str::to_string),
        }
    }
}

/// `connector` of a series write: replaces the stored one whole.
#[derive(Clone, Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ConnectorInput {
    pub kind: ConnectorKind,
    /// The kind's parameters (`cnb_fx`: `currency`; `cnb_pribor`: `tenor`
    /// 1d/1w/2w/1m/2m/3m/6m/9m/1y; `csu_cpi`: `index` (optional); `ecb`:
    /// `key`; `fred`: `id`; `arad`: `indicator`; `tiingo` / `twelvedata`:
    /// `symbol`; `cnb_repo`: none).
    #[serde(default)]
    #[schema(value_type = Option<Object>)]
    pub params: Option<Map<String, Value>>,
    /// Default `none`.
    #[serde(default)]
    pub transform: Option<ConnectorTransform>,
}

/// The credit line of a connector's source.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct Attribution {
    pub text: String,
    /// Where the credit links to (ARAD asks for a link).
    pub url: Option<String>,
}
