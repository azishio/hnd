//! Contract checks emit typed details. A diagnostic has one fixed severity,
//! regardless of whether it occurs at a physical port or a re-export.
use super::{PortId, Vid};
use serde::Serialize;
use std::collections::BTreeSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    Warning,
    Unknown,
    Fail,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "code", content = "detail", rename_all = "kebab-case")]
pub enum Diagnostic {
    Private {},
    HiddenEndpoint {},
    Trunk {
        expected: BTreeSet<Vid>,
        actual: BTreeSet<Vid>,
    },
    ServiceTag {
        service: String,
        expected: Vid,
        actual: Option<Vid>,
    },
    AliasTag {
        service: String,
        expected: Vid,
        child: Vid,
    },
    PeerContract {
        service: String,
        tags: [Vid; 2],
    },
    PeerTag {
        service: String,
        tags: [Option<Vid>; 2],
    },
    UnmappedCommonTag {
        vid: Vid,
        endpoints: [PortId; 2],
    },
}

impl Diagnostic {
    pub fn level(&self) -> Level {
        match self {
            Self::Private {} | Self::HiddenEndpoint {} => Level::Unknown,
            Self::UnmappedCommonTag { .. } => Level::Warning,
            Self::Trunk { .. }
            | Self::ServiceTag { .. }
            | Self::AliasTag { .. }
            | Self::PeerContract { .. }
            | Self::PeerTag { .. } => Level::Fail,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Finding {
    pub subject: String,
    pub level: Level,
    #[serde(flatten)]
    pub diagnostic: Diagnostic,
}

impl Finding {
    pub fn new(subject: impl Into<String>, diagnostic: Diagnostic) -> Self {
        Self {
            subject: subject.into(),
            level: diagnostic.level(),
            diagnostic,
        }
    }
}
