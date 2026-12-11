use std::collections::HashMap;

use nexa_sdk::core::AppArchetype;
use nexa_sdk::os::DeepLink;
use nexa_sdk::plugin::{Capability, PluginManifest, PluginRuntimeKind};
use nexa_sdk::NexaAppBuilder;

fn main() -> anyhow::Result<()> {
    let app = NexaAppBuilder::new(
        "com.nexa.enterprise-app-demo",
        "Nexa Enterprise ERP Shell",
        AppArchetype::EnterpriseApp,
    )
    .build()?;

    app.i18n.insert_messages(
        "zh-CN",
        HashMap::from([("erp.approval".into(), "待审批单据".into())]),
    );
    app.plugins.install(
        PluginManifest {
            id: "com.nexa.erp.legacy-portal".into(),
            name: "Legacy Approval WebView".into(),
            version: "1.0.0".into(),
            runtime: PluginRuntimeKind::GpuiShellJs,
            entrypoint: "portal.js".into(),
            requested_capabilities: vec![Capability::WebViewEmbed],
            contributed_panels: vec!["webview-portal".into()],
            contributed_commands: vec![],
        },
        vec![Capability::WebViewEmbed],
    )?;
    app.plugins.activate("com.nexa.erp.legacy-portal")?;

    let link = DeepLink::parse("nexa://approval/detail?ticket=PO-2026-0091")?;
    println!(
        "[enterprise-app-demo] {} -> ticket={:?}",
        app.i18n.t("erp.approval"),
        link.query.get("ticket")
    );
    app.run()
}
