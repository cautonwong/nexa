use nexa_sdk::command::{CommandRegistry, CommandSpec};
use nexa_sdk::core::{AppArchetype, KernelContext, PlatformModule};
use nexa_sdk::runtime::BackgroundRuntime;
use nexa_sdk::NexaAppBuilder;
use serde_json::json;

struct MarketFeedModule;

impl PlatformModule for MarketFeedModule {
    fn id(&self) -> &'static str {
        "dashboard.market_feed"
    }

    fn on_startup(&self, ctx: &KernelContext) -> anyhow::Result<()> {
        let commands = ctx.services.require::<CommandRegistry>()?;
        commands.register(
            CommandSpec {
                id: "market.subscribe".into(),
                title: "Subscribe Ticker Stream".into(),
                category: "Market".into(),
                default_keystroke: Some("cmd-m".into()),
                when: None,
            },
            |args| {
                let symbol = args["symbol"].as_str().unwrap_or("BTC-USD");
                Ok(json!({ "subscribed": symbol, "latency_ms": 4 }))
            },
        );

        let rt = ctx.services.require::<BackgroundRuntime>()?;
        let job = rt.spawn("market-snapshot", |_token| {
            Ok(Some("loaded 12000 orderbook levels".into()))
        });
        job.join();
        Ok(())
    }
}

fn main() -> anyhow::Result<()> {
    let app = NexaAppBuilder::new(
        "com.nexa.dashboard-demo",
        "Nexa Trading & Telemetry Terminal",
        AppArchetype::Dashboard,
    )
    .with_module(MarketFeedModule)
    .build()?;

    let res = app
        .commands
        .execute("market.subscribe", &json!({ "symbol": "NVDA" }))?;
    println!("[dashboard-demo] subscribe result: {res}");
    println!("[dashboard-demo] density: {:?}", app.themes.density());
    app.run()
}
