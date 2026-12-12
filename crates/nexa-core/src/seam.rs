//! Trait + Registry seam architecture and data-driven catalogues (v2.1).
//!
//! New protocols, app archetypes, and inspector widgets land behind open
//! trait seams rather than closed `match` enums, enabling both human and
//! AI-agent contributors to extend Nexa by adding one file + one registration.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::sync::{Arc, RwLock};

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::AppArchetype;

#[derive(Debug, Error)]
pub enum SeamError {
    #[error("seam item `{0}` is already registered")]
    DuplicateId(String),
    #[error("seam item `{0}` not found")]
    NotFound(String),
    #[error("protocol decode failed: {0}")]
    DecodeFailed(String),
    #[error("protocol encode failed: {0}")]
    EncodeFailed(String),
    #[error("invalid catalogue manifest: {0}")]
    InvalidCatalogue(String),
}

/// Data-driven metadata describing a wire or hardware protocol codec.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProtocolDescriptor {
    pub id: String,
    pub name: String,
    pub version: String,
    pub framing: String,
    pub default_baud: Option<u32>,
    pub checksum_algo: String,
    pub supports_streaming: bool,
}

/// Normalized output of any registered `ProtocolCodec`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DecodedFrame {
    pub protocol_id: String,
    pub address: String,
    pub function_code: String,
    pub payload_hex: String,
    pub summary: String,
    pub metrics: BTreeMap<String, String>,
}

/// Open trait seam for binary/industrial/network protocol codecs.
pub trait ProtocolCodec: Send + Sync {
    fn descriptor(&self) -> ProtocolDescriptor;
    fn verify_checksum(&self, raw: &[u8]) -> bool;
    fn decode(&self, raw: &[u8]) -> Result<DecodedFrame, SeamError>;
    fn encode(&self, command: &str, payload: &[u8]) -> Result<Vec<u8>, SeamError>;
}

/// Thread-safe runtime registry of protocol codecs.
#[derive(Default)]
pub struct ProtocolRegistry {
    codecs: RwLock<BTreeMap<String, Arc<dyn ProtocolCodec>>>,
}

impl ProtocolRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&self, codec: Arc<dyn ProtocolCodec>) -> Result<(), SeamError> {
        let id = codec.descriptor().id;
        let mut guard = self.codecs.write().expect("protocol registry lock poisoned");
        if guard.contains_key(&id) {
            return Err(SeamError::DuplicateId(id));
        }
        guard.insert(id, codec);
        Ok(())
    }

    pub fn get(&self, id: &str) -> Option<Arc<dyn ProtocolCodec>> {
        self.codecs
            .read()
            .expect("protocol registry lock poisoned")
            .get(id)
            .cloned()
    }

    pub fn list_descriptors(&self) -> Vec<ProtocolDescriptor> {
        self.codecs
            .read()
            .expect("protocol registry lock poisoned")
            .values()
            .map(|c| c.descriptor())
            .collect()
    }

    /// Auto-detects the first registered codec whose checksum matches and decodes the frame.
    pub fn decode_auto(&self, raw: &[u8]) -> Result<DecodedFrame, SeamError> {
        let codecs: Vec<Arc<dyn ProtocolCodec>> = self
            .codecs
            .read()
            .expect("protocol registry lock poisoned")
            .values()
            .cloned()
            .collect();
        for codec in codecs {
            if codec.verify_checksum(raw) {
                if let Ok(frame) = codec.decode(raw) {
                    return Ok(frame);
                }
            }
        }
        Err(SeamError::DecodeFailed(
            "no registered protocol codec matched frame checksum".into(),
        ))
    }
}

/// Data-driven descriptor for an open-ended desktop application archetype.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArchetypeDescriptor {
    pub id: String,
    pub display_name: String,
    pub description: String,
    pub default_panels: Vec<String>,
    pub supports_hardware: bool,
    pub supports_mcp: bool,
}

/// Open trait seam for application archetypes.
pub trait ArchetypeProvider: Send + Sync {
    fn descriptor(&self) -> ArchetypeDescriptor;
}

struct BuiltinArchetypeProvider(ArchetypeDescriptor);

impl ArchetypeProvider for BuiltinArchetypeProvider {
    fn descriptor(&self) -> ArchetypeDescriptor {
        self.0.clone()
    }
}

/// Thread-safe registry of built-in and custom application archetypes.
#[derive(Default)]
pub struct ArchetypeRegistry {
    providers: RwLock<BTreeMap<String, Arc<dyn ArchetypeProvider>>>,
}

impl ArchetypeRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_builtins() -> Self {
        let reg = Self::new();
        let builtins = [
            (
                AppArchetype::Workbench,
                "Developer Workbench",
                "IDE, code/binary explorer, and protocol debugger",
                vec!["explorer", "editor", "terminal", "inspector"],
                false,
            ),
            (
                AppArchetype::Dashboard,
                "Telemetry Dashboard",
                "High-frequency GPU charts and metrics grid",
                vec!["metrics-nav", "live-charts", "alerts"],
                false,
            ),
            (
                AppArchetype::AiWorkspace,
                "AI Agent Workspace",
                "Multi-agent MCP studio with approval gates and local memory",
                vec!["sessions", "agent-canvas", "mcp-inspector"],
                false,
            ),
            (
                AppArchetype::HardwareConsole,
                "Hardware & IoT Console",
                "Native serial/PTY/fieldbus console with live register map",
                vec!["device-tree", "register-map", "waveform", "mcp-gate"],
                true,
            ),
            (
                AppArchetype::EnterpriseApp,
                "Enterprise Shell",
                "Multi-module local-first ERP/CRM desktop shell",
                vec!["nav-tree", "data-table", "audit-inspector"],
                false,
            ),
        ];

        for (arch, name, desc, panels, hw) in builtins {
            let _ = reg.register(Arc::new(BuiltinArchetypeProvider(ArchetypeDescriptor {
                id: arch.as_str().to_string(),
                display_name: name.to_string(),
                description: desc.to_string(),
                default_panels: panels.into_iter().map(String::from).collect(),
                supports_hardware: hw,
                supports_mcp: true,
            })));
        }
        reg
    }

    pub fn register(&self, provider: Arc<dyn ArchetypeProvider>) -> Result<(), SeamError> {
        let id = provider.descriptor().id;
        let mut guard = self
            .providers
            .write()
            .expect("archetype registry lock poisoned");
        if guard.contains_key(&id) {
            return Err(SeamError::DuplicateId(id));
        }
        guard.insert(id, provider);
        Ok(())
    }

    pub fn get(&self, id: &str) -> Option<ArchetypeDescriptor> {
        self.providers
            .read()
            .expect("archetype registry lock poisoned")
            .get(id)
            .map(|p| p.descriptor())
    }

    pub fn list(&self) -> Vec<ArchetypeDescriptor> {
        self.providers
            .read()
            .expect("archetype registry lock poisoned")
            .values()
            .map(|p| p.descriptor())
            .collect()
    }
}

/// Structured data rendered by any pluggable right-hand Inspector card.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InspectorCardData {
    pub id: String,
    pub title: String,
    pub badge: String,
    pub priority: i32,
    pub rows: Vec<(String, String)>,
}

/// Open trait seam for pluggable Inspector cards.
pub trait InspectorWidgetProvider: Send + Sync {
    fn id(&self) -> &str;
    fn priority(&self) -> i32 {
        0
    }
    fn render_card(&self) -> InspectorCardData;
}

/// Thread-safe registry of Inspector cards sorted by descending priority.
#[derive(Default)]
pub struct InspectorRegistry {
    widgets: RwLock<BTreeMap<String, Arc<dyn InspectorWidgetProvider>>>,
}

impl InspectorRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&self, widget: Arc<dyn InspectorWidgetProvider>) -> Result<(), SeamError> {
        let id = widget.id().to_string();
        let mut guard = self
            .widgets
            .write()
            .expect("inspector registry lock poisoned");
        if guard.contains_key(&id) {
            return Err(SeamError::DuplicateId(id));
        }
        guard.insert(id, widget);
        Ok(())
    }

    pub fn render_all_sorted(&self) -> Vec<InspectorCardData> {
        let mut cards: Vec<InspectorCardData> = self
            .widgets
            .read()
            .expect("inspector registry lock poisoned")
            .values()
            .map(|w| w.render_card())
            .collect();
        cards.sort_by(|a, b| b.priority.cmp(&a.priority).then_with(|| a.id.cmp(&b.id)));
        cards
    }
}

/// Data-over-code catalogue entry describing a Nexa app, protocol, or plugin.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogueEntry {
    pub id: String,
    pub kind: String,
    pub title: String,
    pub version: String,
    pub archetype: String,
    pub protocols: Vec<String>,
    pub requires_mcp_consent: bool,
}

/// Root JSON catalogue manifest for dynamic app/protocol discovery.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogueManifest {
    pub schema_version: String,
    pub entries: Vec<CatalogueEntry>,
}

impl CatalogueManifest {
    pub fn validate(&self) -> Result<(), SeamError> {
        if self.schema_version.trim().is_empty() {
            return Err(SeamError::InvalidCatalogue("missing schema_version".into()));
        }
        let mut seen = std::collections::HashSet::new();
        for entry in &self.entries {
            if entry.id.trim().is_empty() || entry.title.trim().is_empty() {
                return Err(SeamError::InvalidCatalogue(
                    "entry id and title must be non-empty".into(),
                ));
            }
            if !seen.insert(&entry.id) {
                return Err(SeamError::DuplicateId(entry.id.clone()));
            }
        }
        Ok(())
    }

    pub fn save_json(&self, path: impl AsRef<Path>) -> Result<(), SeamError> {
        self.validate()?;
        let data = serde_json::to_string_pretty(self)
            .map_err(|e| SeamError::InvalidCatalogue(e.to_string()))?;
        fs::write(path, data).map_err(|e| SeamError::InvalidCatalogue(e.to_string()))
    }

    pub fn load_json(path: impl AsRef<Path>) -> Result<Self, SeamError> {
        let raw = fs::read_to_string(path).map_err(|e| SeamError::InvalidCatalogue(e.to_string()))?;
        let manifest: Self =
            serde_json::from_str(&raw).map_err(|e| SeamError::InvalidCatalogue(e.to_string()))?;
        manifest.validate()?;
        Ok(manifest)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct MockXorProtocol;

    impl ProtocolCodec for MockXorProtocol {
        fn descriptor(&self) -> ProtocolDescriptor {
            ProtocolDescriptor {
                id: "xor-v1".into(),
                name: "XOR Framed Telemetry".into(),
                version: "1.0.0".into(),
                framing: "0xAA <len> <payload> <xor>".into(),
                default_baud: Some(115200),
                checksum_algo: "XOR-8".into(),
                supports_streaming: true,
            }
        }

        fn verify_checksum(&self, raw: &[u8]) -> bool {
            if raw.len() < 4 || raw[0] != 0xAA {
                return false;
            }
            let expected = raw[..raw.len() - 1].iter().fold(0u8, |acc, b| acc ^ b);
            expected == *raw.last().unwrap()
        }

        fn decode(&self, raw: &[u8]) -> Result<DecodedFrame, SeamError> {
            if !self.verify_checksum(raw) {
                return Err(SeamError::DecodeFailed("bad XOR checksum".into()));
            }
            let payload = &raw[2..raw.len() - 1];
            let mut metrics = BTreeMap::new();
            metrics.insert("bytes".into(), payload.len().to_string());
            Ok(DecodedFrame {
                protocol_id: "xor-v1".into(),
                address: "0x01".into(),
                function_code: "0x01".into(),
                payload_hex: payload.iter().map(|b| format!("{b:02X}")).collect(),
                summary: format!("XOR frame ({} bytes)", payload.len()),
                metrics,
            })
        }

        fn encode(&self, _command: &str, payload: &[u8]) -> Result<Vec<u8>, SeamError> {
            let mut out = Vec::with_capacity(payload.len() + 3);
            out.push(0xAA);
            out.push(payload.len() as u8);
            out.extend_from_slice(payload);
            let xor = out.iter().fold(0u8, |acc, b| acc ^ b);
            out.push(xor);
            Ok(out)
        }
    }

    struct CustomArchetype;
    impl ArchetypeProvider for CustomArchetype {
        fn descriptor(&self) -> ArchetypeDescriptor {
            ArchetypeDescriptor {
                id: "binary-inspector".into(),
                display_name: "Binary & Packet Inspector".into(),
                description: "Zero-copy ELF/PCAP/HEX analyzer".into(),
                default_panels: vec!["file-tree".into(), "hex-view".into(), "disasm".into()],
                supports_hardware: false,
                supports_mcp: true,
            }
        }
    }

    struct PriorityCard(&'static str, i32);
    impl InspectorWidgetProvider for PriorityCard {
        fn id(&self) -> &str {
            self.0
        }
        fn priority(&self) -> i32 {
            self.1
        }
        fn render_card(&self) -> InspectorCardData {
            InspectorCardData {
                id: self.0.into(),
                title: self.0.into(),
                badge: "OK".into(),
                priority: self.1,
                rows: vec![("state".into(), "active".into())],
            }
        }
    }

    #[test]
    fn protocol_archetype_and_inspector_seams_register_and_dispatch() {
        let protos = ProtocolRegistry::new();
        protos.register(Arc::new(MockXorProtocol)).unwrap();
        assert!(protos.register(Arc::new(MockXorProtocol)).is_err());

        let codec = protos.get("xor-v1").unwrap();
        let encoded = codec.encode("ping", &[0x12, 0x34]).unwrap();
        let decoded = protos.decode_auto(&encoded).unwrap();
        assert_eq!(decoded.protocol_id, "xor-v1");
        assert_eq!(decoded.payload_hex, "1234");

        let archs = ArchetypeRegistry::with_builtins();
        assert_eq!(archs.list().len(), 5);
        archs.register(Arc::new(CustomArchetype)).unwrap();
        assert_eq!(archs.list().len(), 6);
        assert!(archs.get("binary-inspector").is_some());

        let insp = InspectorRegistry::new();
        insp.register(Arc::new(PriorityCard("low", 10))).unwrap();
        insp.register(Arc::new(PriorityCard("high", 90))).unwrap();
        let cards = insp.render_all_sorted();
        assert_eq!(cards[0].id, "high");
        assert_eq!(cards[1].id, "low");
    }

    #[test]
    fn catalogue_manifest_roundtrips_and_rejects_duplicates() {
        let dir = std::env::temp_dir().join("nexa-seam-catalogue-test");
        let _ = fs::create_dir_all(&dir);
        let path = dir.join("catalogue.json");

        let manifest = CatalogueManifest {
            schema_version: "2.1.0".into(),
            entries: vec![CatalogueEntry {
                id: "nexa-meter-studio".into(),
                kind: "app".into(),
                title: "Nexa Meter Studio".into(),
                version: "2.8.0".into(),
                archetype: "hardware-console".into(),
                protocols: vec!["dlt645-2007".into(), "modbus-rtu".into()],
                requires_mcp_consent: true,
            }],
        };
        manifest.save_json(&path).unwrap();
        let loaded = CatalogueManifest::load_json(&path).unwrap();
        assert_eq!(loaded, manifest);

        let dup = CatalogueManifest {
            schema_version: "2.1.0".into(),
            entries: vec![manifest.entries[0].clone(), manifest.entries[0].clone()],
        };
        assert!(dup.validate().is_err());
        let _ = fs::remove_dir_all(&dir);
    }
}
