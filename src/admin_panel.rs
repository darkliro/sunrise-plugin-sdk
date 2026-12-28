//! Host-rendered admin console panels with bounded widget variants.

use std::collections::BTreeMap;

use crate::component::Component;
use crate::error::SdkResult;
use crate::identity::{InventoryId, WorldId};

/// Reference to evidence backing an admin panel or action.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct EvidenceRef {
    pub kind: String,
    pub id: String,
    pub label: Option<String>,
    pub uri: Option<String>,
}

impl EvidenceRef {
    pub fn new(kind: impl Into<String>, id: impl Into<String>) -> Self {
        Self {
            kind: kind.into(),
            id: id.into(),
            label: None,
            uri: None,
        }
    }

    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }

    pub fn with_uri(mut self, uri: impl Into<String>) -> Self {
        self.uri = Some(uri.into());
        self
    }
}

/// Navigation link between panels.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct PanelLink {
    pub target: String,
    pub label: Component,
}

impl PanelLink {
    pub fn new(target: impl Into<String>, label: Component) -> Self {
        Self {
            target: target.into(),
            label,
        }
    }
}

/// One bounded admin panel widget.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum PanelWidget {
    Text {
        text: Component,
    },
    Metric {
        label: String,
        value: f64,
        unit: Option<String>,
    },
    Table {
        columns: Vec<String>,
        rows: Vec<Vec<String>>,
    },
    InventoryGrid {
        inventory_id: InventoryId,
        title: Option<Component>,
    },
    ChunkHeatmap {
        world: WorldId,
        cells: Vec<(i32, i32, f64)>,
    },
    TimelineDiff {
        entries: Vec<(u64, String)>,
    },
    TimeSeries {
        points: Vec<(u64, f64)>,
    },
    Log {
        lines: Vec<String>,
    },
    LinkList {
        links: Vec<PanelLink>,
    },
}

impl PanelWidget {
    pub fn new(text: Component) -> Self {
        Self::Text { text }
    }

    pub fn metric(label: impl Into<String>, value: f64) -> Self {
        Self::Metric {
            label: label.into(),
            value,
            unit: None,
        }
    }

    pub fn inventory_grid(inventory_id: InventoryId) -> Self {
        Self::InventoryGrid {
            inventory_id,
            title: None,
        }
    }

    pub fn chunk_heatmap(world: WorldId, cells: Vec<(i32, i32, f64)>) -> Self {
        Self::ChunkHeatmap { world, cells }
    }

    pub fn timeline_diff(entries: Vec<(u64, String)>) -> Self {
        Self::TimelineDiff { entries }
    }

    pub fn time_series(points: Vec<(u64, f64)>) -> Self {
        Self::TimeSeries { points }
    }

    pub fn log(lines: Vec<String>) -> Self {
        Self::Log { lines }
    }

    pub fn link_list(links: Vec<PanelLink>) -> Self {
        Self::LinkList { links }
    }
}

/// A user action submitted against a panel revision.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct PanelAction {
    pub panel: String,
    pub action: String,
    pub revision: u64,
    pub payload: BTreeMap<String, String>,
}

impl PanelAction {
    pub fn new(panel: impl Into<String>, action: impl Into<String>, revision: u64) -> Self {
        Self {
            panel: panel.into(),
            action: action.into(),
            revision,
            payload: BTreeMap::new(),
        }
    }

    pub fn with_payload(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.payload.insert(key.into(), value.into());
        self
    }
}

/// A panel exposed to the admin console.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct PanelDescriptor {
    pub id: String,
    pub title: Component,
    pub revision: u64,
    pub widgets: Vec<PanelWidget>,
    pub links: Vec<PanelLink>,
    pub evidence: Vec<EvidenceRef>,
}

impl PanelDescriptor {
    pub fn new(id: impl Into<String>, title: Component) -> Self {
        Self {
            id: id.into(),
            title,
            revision: 0,
            widgets: Vec::new(),
            links: Vec::new(),
            evidence: Vec::new(),
        }
    }

    pub fn with_revision(mut self, revision: u64) -> Self {
        self.revision = revision;
        self
    }

    pub fn with_widget(mut self, widget: PanelWidget) -> Self {
        self.widgets.push(widget);
        self
    }

    pub fn with_widgets(mut self, widgets: Vec<PanelWidget>) -> Self {
        self.widgets = widgets;
        self
    }

    pub fn with_link(mut self, link: PanelLink) -> Self {
        self.links.push(link);
        self
    }

    pub fn with_evidence(mut self, evidence: EvidenceRef) -> Self {
        self.evidence.push(evidence);
        self
    }
}

/// Host surface for admin console panels, actions, and evidence retrieval.
pub trait AdminConsoleHost {
    fn panels(&self) -> Vec<PanelDescriptor>;

    fn panel(&self, id: &str) -> Option<PanelDescriptor> {
        self.panels().into_iter().find(|panel| panel.id == id)
    }

    fn submit_panel_action(&mut self, action: PanelAction) -> SdkResult<()>;

    fn evidence(&self, reference: &EvidenceRef) -> Option<Vec<u8>>;
}
