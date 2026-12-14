#![forbid(unsafe_code)]
pub mod state_slots;
pub use state_slots::StateSlots;
pub mod flight_recorder;
pub use flight_recorder::{Breadcrumb, BreadcrumbLevel, CrashReportBundle, FlightRecorder, ReleaseChannel, compute_crash_fingerprint, scrub_pii};
pub mod audit;
pub use audit::{AuditEntry, AuditError, AuditLog, AuditOutcome, AuditQuery, GENESIS_HASH, authorize_and_audit};
pub mod rbac;
pub mod seam;
pub use rbac::{PasswordDigest, RbacError, RbacManager, Role, SessionToken, UserAccount, pbkdf2_hmac_sha256, permission_matches};
pub use seam::{ArchetypeDescriptor, ArchetypeProvider, ArchetypeRegistry, CatalogueEntry, CatalogueManifest, DecodedFrame, InspectorCardData, InspectorRegistry, InspectorWidgetProvider, ProtocolCodec, ProtocolDescriptor, ProtocolRegistry, SeamError};
pub mod diagnostics;
pub use diagnostics::{RotatingFileLogger, install_crash_hook, write_crash_report};
use std::any::{Any, TypeId};
use std::collections::HashMap;
use std::sync::{Arc, RwLock};

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// The five canonical PC desktop software archetypes supported out of the box.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AppArchetype {
    /// IDE, database client, API/gRPC debugger, developer workbench.
    Workbench,
    /// Financial terminal, observability dashboard, real-time metrics grid.
    Dashboard,
    /// AI Agent studio, chat + tool inspector, local-first knowledge base.
    AiWorkspace,
    /// Embedded / industrial / IoT console with live telemetry & registers.
    HardwareConsole,
    /// Enterprise ERP/CRM desktop shell with optional WebView escape hatch.
    EnterpriseApp,
}

impl AppArchetype {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Workbench => "workbench",
            Self::Dashboard => "dashboard",
            Self::AiWorkspace => "ai-workspace",
            Self::HardwareConsole => "hardware-console",
            Self::EnterpriseApp => "enterprise-app",
        }
    }

    pub fn parse(input: &str) -> Option<Self> {
        match input.trim().to_ascii_lowercase().as_str() {
            "workbench" | "ide" => Some(Self::Workbench),
            "dashboard" | "terminal" => Some(Self::Dashboard),
            "ai" | "ai-workspace" | "knowledge" => Some(Self::AiWorkspace),
            "hardware" | "hardware-console" | "iot" => Some(Self::HardwareConsole),
            "enterprise" | "enterprise-app" | "erp" => Some(Self::EnterpriseApp),
            _ => None,
        }
    }
}

#[derive(Debug, Error)]
pub enum CoreError {
    #[error("service `{0}` is not registered")]
    ServiceNotFound(&'static str),
    #[error("module `{0}` is already registered")]
    DuplicateModule(String),
}

/// Type-safe, thread-safe application-scoped dependency injection container.
#[derive(Default)]
pub struct ServiceRegistry {
    services: RwLock<HashMap<TypeId, Arc<dyn Any + Send + Sync>>>,
}

impl ServiceRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register<T: Send + Sync + 'static>(&self, service: T) {
        let mut map = self.services.write().expect("service registry lock poisoned");
        map.insert(TypeId::of::<T>(), Arc::new(service));
    }

    pub fn register_arc<T: Send + Sync + 'static>(&self, service: Arc<T>) {
        let mut map = self.services.write().expect("service registry lock poisoned");
        map.insert(TypeId::of::<T>(), service);
    }

    pub fn get<T: Send + Sync + 'static>(&self) -> Option<Arc<T>> {
        let map = self.services.read().expect("service registry lock poisoned");
        map.get(&TypeId::of::<T>())
            .and_then(|svc| Arc::clone(svc).downcast::<T>().ok())
    }

    pub fn require<T: Send + Sync + 'static>(&self) -> Result<Arc<T>, CoreError> {
        self.get::<T>()
            .ok_or_else(|| CoreError::ServiceNotFound(std::any::type_name::<T>()))
    }
}

type ErasedHandler = Arc<dyn Fn(&dyn Any) + Send + Sync>;

/// Typed synchronous event bus for decoupled cross-module communication.
#[derive(Default)]
pub struct EventBus {
    subscribers: RwLock<HashMap<TypeId, Vec<ErasedHandler>>>,
}

impl EventBus {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn subscribe<E, F>(&self, handler: F)
    where
        E: 'static,
        F: Fn(&E) + Send + Sync + 'static,
    {
        let mut subs = self.subscribers.write().expect("event bus lock poisoned");
        let entry = subs.entry(TypeId::of::<E>()).or_default();
        entry.push(Arc::new(move |any_event| {
            if let Some(event) = any_event.downcast_ref::<E>() {
                handler(event);
            }
        }));
    }

    pub fn publish<E: 'static>(&self, event: &E) {
        let handlers = {
            let subs = self.subscribers.read().expect("event bus lock poisoned");
            subs.get(&TypeId::of::<E>()).cloned().unwrap_or_default()
        };
        for handler in handlers {
            handler(event);
        }
    }
}

/// Core kernel context shared across modules during bootstrap and runtime.
pub struct KernelContext {
    pub app_id: String,
    pub app_name: String,
    pub archetype: AppArchetype,
    pub services: ServiceRegistry,
    pub events: EventBus,
}

impl KernelContext {
    pub fn new(
        app_id: impl Into<String>,
        app_name: impl Into<String>,
        archetype: AppArchetype,
    ) -> Self {
        Self {
            app_id: app_id.into(),
            app_name: app_name.into(),
            archetype,
            services: ServiceRegistry::new(),
            events: EventBus::new(),
        }
    }
}

/// Lifecycle contract implemented by every first-party or domain module.
pub trait PlatformModule: Send + Sync + 'static {
    fn id(&self) -> &'static str;

    fn register_services(&self, _ctx: &KernelContext) -> anyhow::Result<()> {
        Ok(())
    }

    fn on_startup(&self, _ctx: &KernelContext) -> anyhow::Result<()> {
        Ok(())
    }

    fn on_shutdown(&self, _ctx: &KernelContext) -> anyhow::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[derive(Debug)]
    struct CounterService(AtomicUsize);

    #[derive(Debug)]
    struct PingEvent(usize);

    #[test]
    fn service_registry_registers_and_resolves() {
        let registry = ServiceRegistry::new();
        registry.register(CounterService(AtomicUsize::new(42)));
        let svc = registry.require::<CounterService>().unwrap();
        assert_eq!(svc.0.load(Ordering::SeqCst), 42);
    }

    #[test]
    fn event_bus_dispatches_typed_events() {
        let bus = EventBus::new();
        let seen = Arc::new(AtomicUsize::new(0));
        let seen_clone = Arc::clone(&seen);
        bus.subscribe::<PingEvent, _>(move |ev| {
            seen_clone.fetch_add(ev.0, Ordering::SeqCst);
        });
        bus.publish(&PingEvent(7));
        bus.publish(&PingEvent(5));
        assert_eq!(seen.load(Ordering::SeqCst), 12);
    }

    #[test]
    fn archetype_parsing_handles_aliases() {
        assert_eq!(AppArchetype::parse("ide"), Some(AppArchetype::Workbench));
        assert_eq!(
            AppArchetype::parse("hardware"),
            Some(AppArchetype::HardwareConsole)
        );
        assert_eq!(AppArchetype::parse("unknown"), None);
    }
}
