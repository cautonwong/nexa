mod advisor;
mod engine;

use std::env;
use std::fs;
use std::path::PathBuf;

use anyhow::Context;
use engine::{DataStudioEngine, classify_sql, export_csv_rfc4180, export_ndjson};
use nexa_sdk::core::{AppArchetype, InspectorCardData};
use nexa_sdk::gpui_host::{LiveActionSpec, LiveDataRow, LiveShellData};
use std::sync::{Arc, Mutex};
use nexa_sdk::NexaAppBuilder;

fn print_usage() {
    println!(
        "nexa-data-studio — Native SQLite & RFC-4180 CSV Explorer with AI SQL Safety Gate\n\n\
         USAGE:\n\
         \tnexa-data-studio <file.db|file.csv> [--query \"SELECT ...\"] [--headless] [--json]\n\
         \tnexa-data-studio --help"
    );
}

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.iter().any(|a| a == "-h" || a == "--help") {
        print_usage();
        return Ok(());
    }
    if args.first().map(String::as_str) == Some("--advise") {
        let db = args.get(1).context("--advise requires <file.db> <sql>")?;
        let sql = args.get(2).context("--advise requires <file.db> <sql>")?;
        let report = advisor::advise_file_query(db, sql)?;
        println!("{}", serde_json::to_string_pretty(&report)?);
        return Ok(());
    }
    if args.first().map(String::as_str) == Some("--schema-diff") {
        let db_a = args.get(1).context("--schema-diff requires <before.db> <after.db>")?;
        let db_b = args.get(2).context("--schema-diff requires <before.db> <after.db>")?;
        let diff = advisor::diff_file_schemas(db_a, db_b)?;
        println!("{}", serde_json::to_string_pretty(&diff)?);
        return Ok(());
    }

    let mut source_path: Option<PathBuf> = None;
    let mut query: Option<String> = None;
    let mut headless = false;
    let mut json_out = false;
    let mut dump_ddl = false;
    let mut dump_stats = false;
    let mut backup_dest: Option<PathBuf> = None;
    let mut wal_stats = false;
    let mut wal_ckpt = false;
    let mut run_vacuum = false;
    let mut out_ndjson = false;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--query" => {
                query = Some(args.get(i + 1).context("--query requires SQL")?.clone());
                i += 2;
            }
            "--wal-stats" => {
                wal_stats = true;
                headless = true;
                i += 1;
            }
            "--wal-checkpoint" => {
                wal_ckpt = true;
                headless = true;
                i += 1;
            }
            "--vacuum" => {
                run_vacuum = true;
                headless = true;
                i += 1;
            }
            "--export-ndjson" => {
                out_ndjson = true;
                headless = true;
                i += 1;
            }
            "--ddl" => {
                dump_ddl = true;
                headless = true;
                i += 1;
            }
            "--stats" => {
                dump_stats = true;
                headless = true;
                i += 1;
            }
            "--backup" => {
                backup_dest = Some(PathBuf::from(args.get(i + 1).context("--backup requires <dest.db>")?));
                headless = true;
                i += 2;
            }
            "--headless" => {
                headless = true;
                i += 1;
            }
            "--json" => {
                json_out = true;
                headless = true;
                i += 1;
            }
            other if !other.starts_with('-') && source_path.is_none() => {
                source_path = Some(PathBuf::from(other));
                i += 1;
            }
            other => anyhow::bail!("unknown argument `{other}`. Run with --help."),
        }
    }

    let (engine, source_label) = match source_path {
        Some(ref p) if p.extension().and_then(|e| e.to_str()) == Some("csv") => {
            let mut eng = DataStudioEngine::open_in_memory()?;
            let csv_text = fs::read_to_string(p)
                .with_context(|| format!("failed to read CSV {}", p.display()))?;
            let table = p
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("imported_csv")
                .replace('-', "_");
            eng.import_csv(&table, &csv_text)?;
            (eng, format!("CSV: {}", p.display()))
        }
        Some(ref p) => {
            let eng = DataStudioEngine::open_file(p)?;
            (eng, format!("SQLite: {}", p.display()))
        }
        None => {
            let mut eng = DataStudioEngine::open_in_memory()?;
            eng.import_csv(
                "telemetry_samples",
                "meter_id,voltage_v,current_a,status\nM-001,220.4,1.520,SYNCED\nM-002,220.6,1.495,SYNCED\nM-003,219.9,1.610,CALIB_PENDING\n",
            )?;
            (eng, "In-Memory SQLite (pass <file.db|file.csv> to open real data)".into())
        }
    };

    if wal_stats {
        let src = source_path.as_ref().context("--wal-stats requires a SQLite .db source path")?;
        println!("{}", serde_json::to_string_pretty(&nexa_sdk::storage::inspect_sqlite_page_stats(src)?)?);
        return Ok(());
    }
    if wal_ckpt {
        let src = source_path.as_ref().context("--wal-checkpoint requires a SQLite .db source path")?;
        let res = nexa_sdk::storage::checkpoint_sqlite_wal(src, nexa_sdk::storage::WalCheckpointMode::Truncate)?;
        println!("{}", serde_json::to_string_pretty(&res)?);
        return Ok(());
    }
    if run_vacuum {
        let src = source_path.as_ref().context("--vacuum requires a SQLite .db source path")?;
        println!("{}", serde_json::to_string_pretty(&nexa_sdk::storage::vacuum_sqlite_compact(src)?)?);
        return Ok(());
    }
        if let Some(ref dest) = backup_dest {
        let src = source_path.as_ref().context("--backup requires a SQLite .db source path")?;
        let manifest = nexa_sdk::storage::backup_sqlite_snapshot(src, dest)?;
        println!("{}", serde_json::to_string_pretty(&manifest)?);
        return Ok(());
    }
    if dump_ddl {
        println!("{}", engine.export_schema_ddl()?);
        return Ok(());
    }
    if dump_stats {
        println!("{}", serde_json::to_string_pretty(&engine.query_table_stats()?)?);
        return Ok(());
    }
        let schema = engine.introspect_schema()?;
    let active_sql = match query {
        Some(q) => q,
        None => schema
            .first()
            .map(|t| format!("SELECT * FROM \"{}\" LIMIT 20", t.name))
            .unwrap_or_else(|| "SELECT sqlite_version() AS version".into()),
    };

    let risk = classify_sql(&active_sql);
    let page = engine.query_read_only(&active_sql)?;
    if out_ndjson {
        println!("{}", export_ndjson(&page));
        return Ok(());
    }
    let _plan = engine.explain_query_plan(&active_sql).unwrap_or_default();
    let _csv_preview = export_csv_rfc4180(&page);
    let _first_page = schema.first().and_then(|t| engine.query_table_page(&t.name, 10, 0).ok());

    if headless {
        if json_out {
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "source": source_label,
                    "sql": active_sql,
                    "risk_class": risk,
                    "schema": schema,
                    "columns": page.columns,
                    "rows": page.rows,
                }))?
            );
        } else {
            println!("=== {source_label} ===");
            println!("SQL: {active_sql}");
            println!("{}", page.columns.join(" | "));
            for r in &page.rows {
                println!("{}", r.join(" | "));
            }
        }
        return Ok(());
    }

    let live_rows: Vec<LiveDataRow> = page
        .rows
        .iter()
        .enumerate()
        .map(|(idx, r)| LiveDataRow {
            key: format!("#{:03}", idx + 1),
            label: r.first().cloned().unwrap_or_default(),
            value: r.iter().skip(1).cloned().collect::<Vec<_>>().join(" · "),
            tag: Some(format!("{} cols", r.len())),
            highlight: idx == 0,
        })
        .collect();

    let inspector_cards: Vec<InspectorCardData> = schema
        .iter()
        .map(|t| InspectorCardData {
            id: format!("tbl-{}", t.name),
            title: format!("TABLE: {}", t.name),
            badge: format!("{} ROWS", t.row_count),
            priority: 100,
            rows: vec![
                ("Columns".into(), t.columns.join(", ")),
                ("SQL Gate".into(), format!("{risk:?}")),
            ],
        })
        .collect();

    let live = LiveShellData {
        header_subtitle: format!("{source_label} · {} table(s)", schema.len()),
        status_badge: "AI SQL READ-ONLY GATE".into(),
        actions: vec![
            LiveActionSpec { id: "refresh-query".into(), label: "Re-Run SQL".into(), primary: true },
            LiveActionSpec { id: "test-drop-gate".into(), label: "Test DROP Gate".into(), primary: false },
        ],
        filter_query: String::new(),
        selected_row: Some(0),
        tab_titles: vec![
            schema
                .first()
                .map(|t| format!("Table: {}", t.name))
                .unwrap_or_else(|| "SQL Query".into()),
            "Schema Introspector".into(),
        ],
        chart_title: None,
        chart_badge: None,
        chart_points: vec![],
        rows: live_rows,
        inspector_cards,
        bottom_log_lines: vec![
            format!("[data-studio] executed safe query: {active_sql}"),
            format!("[data-studio] returned {} rows", page.rows.len()),
        ],
        ..Default::default()
    };

    let eng_arc = Arc::new(Mutex::new(engine));
    let sql_for_handler = active_sql.clone();
    let handler = Arc::new(move |action_id: &str, data: &mut LiveShellData| -> Result<String, String> {
        let eng = eng_arc.lock().map_err(|_| "db lock poisoned".to_string())?;
        match action_id {
            "refresh-query" => {
                let page = eng.query_read_only(&sql_for_handler).map_err(|e| e.to_string())?;
                data.rows = page
                    .rows
                    .iter()
                    .enumerate()
                    .map(|(idx, r)| LiveDataRow {
                        key: format!("#{:03}", idx + 1),
                        label: r.first().cloned().unwrap_or_default(),
                        value: r.iter().skip(1).cloned().collect::<Vec<_>>().join(" · "),
                        tag: Some(format!("{} cols", r.len())),
                        highlight: idx == 0,
                    })
                    .collect();
                Ok(format!("Re-executed SQL: {} rows returned", data.rows.len()))
            }
            "test-drop-gate" => {
                eng.query_read_only("DROP TABLE telemetry_samples").map_err(|e| e.to_string())?;
                Ok("executed".into())
            }
            other => Err(format!("unknown action `{other}`")),
        }
    });

    let app = NexaAppBuilder::new(
        "com.nexa.data-studio",
        "Nexa Data & SQLite Studio v3.2",
        AppArchetype::EnterpriseApp,
    )
    .with_live_data(live)
    .with_live_action_handler(handler)
    .build()?;
    app.run()
}
