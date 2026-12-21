mod advisor;
mod engine;
mod workspace;

use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use anyhow::Context;
use engine::{DataStudioEngine, classify_sql, export_ndjson};
use nexa_sdk::core::AppArchetype;
use nexa_sdk::gpui_host::LiveShellData;
use nexa_sdk::NexaAppBuilder;
use nexa_sdk::mcp::{McpServerResource, StdioMcpServer};
use workspace::{SqlExecutionOutcome, SqlWorkspaceState};

fn print_usage() {
    println!(
        "nexa-data-studio — Native SQLite & RFC-4180 CSV Explorer with AI SQL Safety Gate\n\n\
         USAGE:\n\
         \tnexa-data-studio <file.db|file.csv> [--query \"SELECT ...\"] [--headless] [--json]\n\
         \tnexa-data-studio --advise <file.db> <sql>\n\
         \tnexa-data-studio --schema-diff <before.db> <after.db>\n\
         \tnexa-data-studio --help"
    );
}

pub fn run_with_args(args: Vec<String>) -> anyhow::Result<()> {
    if args.iter().any(|a| a == "-h" || a == "--help") {
        print_usage();
        return Ok(());
    }
    if nexa_sdk::try_handle_platform_cli("Nexa Data Studio", &args, || {
        let mut eng = DataStudioEngine::open_in_memory()?;
        eng.import_csv(
            "telemetry_samples",
            "meter_id,voltage_v,current_a,status\nM-001,220.4,1.520,SYNCED\nM-002,220.6,1.495,SYNCED\n",
        )?;
        let ws = SqlWorkspaceState::new(eng, "In-Memory SQLite".into(), None, None)?;
        Ok(ws.build_live_shell_data())
    })? {
        return Ok(());
    }
    if args.first().map(String::as_str) == Some("--mcp-stdio") {
        let allow_destructive = args.iter().any(|a| a == "--allow-destructive");
        return run_data_mcp_stdio(allow_destructive);
    }
    if args.first().map(String::as_str) == Some("--advise") {
        let db = args.get(1).context("--advise requires <file.db> <sql>")?;
        let sql = args.get(2).context("--advise requires <file.db> <sql>")?;
        let report = advisor::advise_file_query(db, sql)?;
        println!("{}", serde_json::to_string_pretty(&report)?);
        return Ok(());
    }
    if args.first().map(String::as_str) == Some("--hybrid-search") {
        let q = args.get(1).context("--hybrid-search requires <query>")?;
        let hybrid_path = std::env::temp_dir().join("nexa-data-studio-v1.hybrid.db");
        let idx = nexa_sdk::storage::HybridSearchIndex::open(&hybrid_path)?;
        idx.upsert("telemetry_samples", "Telemetry Samples Table", "meter_id voltage_v current_a status SYNCED CALIB_PENDING 220.4V")?;
        idx.upsert("calibration_audit", "Calibration Audit Table", "meter_id gain_a phase_deg operator lab-bench")?;
        let hits = idx.search_hybrid(q, 10)?;
        println!("{}", serde_json::to_string_pretty(&hits)?);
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
                "meter_id,voltage_v,current_a,freq_hz,pf,status\n\
M-001,220.4,1.520,50.00,0.994,SYNCED\n\
M-002,220.6,1.495,50.01,0.991,SYNCED\n\
M-003,219.9,1.610,49.99,0.986,CALIB_PENDING\n\
M-004,221.1,2.340,50.00,0.992,SYNCED\n\
M-005,220.2,0.845,50.02,0.978,SYNCED\n\
M-006,218.7,3.120,49.98,0.965,DRIFT_WARN\n\
M-007,220.5,1.180,50.00,0.995,SYNCED\n\
M-008,220.8,1.905,50.01,0.989,SYNCED\n\
M-009,221.4,2.760,50.00,0.990,SYNCED\n\
M-010,219.5,1.440,49.99,0.983,CALIB_PENDING\n\
M-011,220.1,1.050,50.00,0.996,SYNCED\n\
M-012,220.9,2.115,50.01,0.993,SYNCED\n\
M-013,222.8,4.020,50.03,0.941,ALARM_OV\n\
M-014,220.3,1.675,50.00,0.992,SYNCED\n",
            )?;
            eng.import_csv(
                "calibration_audit",
                "meter_id,gain_a,phase_deg,temp_c,operator,verdict\n\
M-001,1.0002,0.04,24.8,lab-bench-01,PASS\n\
M-002,0.9998,-0.02,24.9,lab-bench-01,PASS\n\
M-003,1.0031,0.18,25.4,lab-bench-02,RECAL\n\
M-004,1.0000,0.01,24.7,lab-bench-01,PASS\n\
M-005,0.9995,-0.05,25.0,lab-bench-03,PASS\n\
M-006,1.0048,0.27,26.1,lab-bench-02,WARN\n\
M-007,1.0001,0.02,24.6,lab-bench-01,PASS\n\
M-008,0.9999,-0.01,24.8,lab-bench-01,PASS\n\
M-009,1.0004,0.06,25.1,lab-bench-03,PASS\n\
M-010,1.0029,0.15,25.5,lab-bench-02,RECAL\n\
M-011,0.9997,-0.03,24.5,lab-bench-01,PASS\n\
M-012,1.0003,0.05,24.9,lab-bench-03,PASS\n\
M-013,1.0062,0.34,27.2,lab-bench-02,FAIL\n\
M-014,1.0000,0.00,24.7,lab-bench-01,PASS\n",
            )?;
            eng.import_csv(
                "alarm_events",
                "event_id,meter_id,code,severity,detail\n\
EVT-901,M-013,0xE102,CRITICAL,Phase A overvoltage 222.8V + THD 4.8%\n\
EVT-902,M-006,0xW204,WARN,Gain drift +0.48% exceeds 0.30% band\n\
EVT-903,M-003,0xI108,INFO,Scheduled DL/T645 recalibration queued\n\
EVT-904,M-010,0xI108,INFO,Phase offset 0.15 deg awaiting sign-off\n\
EVT-905,M-001,0xI001,OK,CRC-16 & SHA-256 WAL checkpoint verified\n\
EVT-906,M-004,0xI001,OK,Auto-zero offset trimmed to 0.01 deg\n",
            )?;
            (eng, "SQLite WAL · meter_lab.db (In-Memory)".into())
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

    let ws = SqlWorkspaceState::new(engine, source_label.clone(), source_path.clone(), query)?;

    if out_ndjson {
        println!("{}", export_ndjson(&ws.last_page));
        return Ok(());
    }

    if headless {
        let risk = classify_sql(&ws.active_sql);
        if json_out {
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "source": ws.source_label,
                    "sql": ws.active_sql,
                    "risk_class": risk,
                    "schema": ws.schema,
                    "columns": ws.last_page.columns,
                    "rows": ws.last_page.rows,
                    "advice": ws.last_advice,
                }))?
            );
        } else {
            println!("=== {} ===", ws.source_label);
            println!("SQL: {}", ws.active_sql);
            println!("{}", ws.last_page.columns.join(" | "));
            for r in &ws.last_page.rows {
                println!("{}", r.join(" | "));
            }
        }
        return Ok(());
    }

    let live = ws.build_live_shell_data();
    let ws_arc = Arc::new(Mutex::new(ws));

    let handler = Arc::new(move |action_id: &str, data: &mut LiveShellData| -> Result<String, String> {
        let mut ws = ws_arc.lock().map_err(|_| "workspace lock poisoned".to_string())?;
        let mut trigger_approval: Option<(String, String, String, u64)> = None;

        let msg = if let Some(path_str) = action_id.strip_prefix("open-file:") {
            ws.open_path(PathBuf::from(path_str.trim()).as_path())
                .map_err(|e| e.to_string())?
        } else if let Some(tbl_name) = action_id.strip_prefix("select-table:") {
            ws.select_table_by_name(tbl_name).map_err(|e| e.to_string())?
        } else {
            match action_id {
                "run-sql" => {
                    let sql = if data.connection_target.trim().is_empty() {
                        ws.active_sql.clone()
                    } else {
                        data.connection_target.trim().to_string()
                    };
                    match ws.execute_sql(&sql).map_err(|e| {
                        let refreshed = ws.build_live_shell_data();
                        *data = refreshed;
                        e.to_string()
                    })? {
                        SqlExecutionOutcome::Executed {
                            row_count,
                            elapsed_ms,
                            advice_summary,
                        } => format!("{row_count} rows in {elapsed_ms:.2} ms · {advice_summary}"),
                        SqlExecutionOutcome::NeedsMcpConsent { sql: gated_sql } => {
                            trigger_approval = Some((
                                "data-studio-mcp".into(),
                                "sqlite/execute_mutating".into(),
                                format!("Approve mutating SQL? `{gated_sql}`"),
                                30_000,
                            ));
                            "Mutating SQL gated — awaiting MCP 2026-07-28 approval".into()
                        }
                    }
                }
                "next-table" => ws.cycle_next_table().map_err(|e| e.to_string())?,
                "prev-history" => {
                    let sql = ws.recall_previous_query().map_err(|e| e.to_string())?;
                    format!("Recalled SQL: {sql}")
                }
                "export-csv" => {
                    let path = ws.export_active_csv_file().map_err(|e| e.to_string())?;
                    format!("Exported RFC-4180 CSV to {}", path.display())
                }
                "test-drop-gate" => {
                    let sql = "DROP TABLE telemetry_samples";
                    let _ = ws.execute_sql(sql);
                    trigger_approval = Some((
                        "data-studio-mcp".into(),
                        "sqlite/drop_table".into(),
                        format!("Destructive DDL detected: `{sql}`"),
                        30_000,
                    ));
                    "DROP TABLE gated by MCP 2026-07-28 Approval Modal".into()
                }
                "mcp-approved" => ws.approve_pending_mutating().map_err(|e| e.to_string())?,
                "mcp-denied" => ws.deny_pending_mutating(),
                other => return Err(format!("unknown action `{other}`")),
            }
        };

        let mut refreshed = ws.build_live_shell_data();
        refreshed.filter_query = data.filter_query.clone();
        refreshed.pending_approval_prompt = trigger_approval;
        *data = refreshed;
        Ok(msg)
    });

    let app = NexaAppBuilder::new(
        "com.nexa.data-studio",
        "Nexa Data & SQLite Studio v1.0 GA",
        AppArchetype::EnterpriseApp,
    )
    .with_live_data(live)
    .with_live_action_handler(handler)
    .build()?;
    app.run()
}

fn run_data_mcp_stdio(allow_destructive: bool) -> anyhow::Result<()> {
    let mut srv = StdioMcpServer::new("nexa-data-studio", "0.3.0")
        .with_allow_destructive(allow_destructive);

    srv.register_resource(McpServerResource {
        uri: "nexa://data-studio/sql-safety-gate".into(),
        name: "AI SQL Safety Gate".into(),
        description: "Blocks mutating/DDL SQL statements unless explicitly approved".into(),
        mime_type: "application/json".into(),
    });

    srv.register_tool(
        "data/list_tables",
        "List all tables in a SQLite database file",
        serde_json::json!({
            "type": "object",
            "properties": { "db_path": { "type": "string" } },
            "required": ["db_path"]
        }),
        false,
        |args| {
            let db_path = args.get("db_path").and_then(|v| v.as_str()).ok_or("missing `db_path`")?;
            let eng = DataStudioEngine::open_file_read_only(&PathBuf::from(db_path)).map_err(|e| e.to_string())?;
            let tables = eng.introspect_schema().map_err(|e| e.to_string())?;
            serde_json::to_value(tables).map_err(|e| e.to_string())
        },
    );

    srv.register_tool(
        "data/query_sql",
        "Execute a read-only SQL query against a SQLite database (protected by AI SQL Safety Gate)",
        serde_json::json!({
            "type": "object",
            "properties": {
                "db_path": { "type": "string" },
                "sql": { "type": "string" }
            },
            "required": ["db_path", "sql"]
        }),
        false,
        |args| {
            let db_path = args.get("db_path").and_then(|v| v.as_str()).ok_or("missing `db_path`")?;
            let sql = args.get("sql").and_then(|v| v.as_str()).ok_or("missing `sql`")?;
            let kind = classify_sql(sql);
            if !matches!(kind, engine::SqlRiskClass::ReadOnly) {
                return Err(format!(
                    "SQL_SAFETY_GATE_BLOCKED: statement classified as {:?}; mutating/DDL SQL requires explicit operator approval",
                    kind
                ));
            }
            let eng = DataStudioEngine::open_file_read_only(&PathBuf::from(db_path)).map_err(|e| e.to_string())?;
            let res = eng.query_read_only(sql).map_err(|e| e.to_string())?;
            serde_json::to_value(res).map_err(|e| e.to_string())
        },
    );

    srv.register_tool(
        "data/advise_query",
        "Run EXPLAIN QUERY PLAN and index advisor on a SQL query",
        serde_json::json!({
            "type": "object",
            "properties": {
                "db_path": { "type": "string" },
                "sql": { "type": "string" }
            },
            "required": ["db_path", "sql"]
        }),
        false,
        |args| {
            let db_path = args.get("db_path").and_then(|v| v.as_str()).ok_or("missing `db_path`")?;
            let sql = args.get("sql").and_then(|v| v.as_str()).ok_or("missing `sql`")?;
            let report = advisor::advise_file_query(db_path, sql).map_err(|e| e.to_string())?;
            serde_json::to_value(report).map_err(|e| e.to_string())
        },
    );

    srv.register_tool(
        "data/schema_diff",
        "Compare table & index schemas between two SQLite databases",
        serde_json::json!({
            "type": "object",
            "properties": {
                "before_db": { "type": "string" },
                "after_db": { "type": "string" }
            },
            "required": ["before_db", "after_db"]
        }),
        false,
        |args| {
            let a = args.get("before_db").and_then(|v| v.as_str()).ok_or("missing `before_db`")?;
            let b = args.get("after_db").and_then(|v| v.as_str()).ok_or("missing `after_db`")?;
            let diff = advisor::diff_file_schemas(a, b).map_err(|e| e.to_string())?;
            serde_json::to_value(diff).map_err(|e| e.to_string())
        },
    );

    eprintln!(
        "[nexa-data-studio] MCP 2026-07-28 stdio server ready ({} tools)",
        srv.tool_count()
    );
    srv.serve_stdio()?;
    Ok(())
}
