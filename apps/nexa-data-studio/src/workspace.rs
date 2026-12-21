//! M4 GA Interactive SQL Workspace State for `nexa-data-studio`.
//!
//! Manages live SQL execution, bounded query history, syntax/error feedback,
//! multi-column virtualized `LiveDataRow` projection, left/inspector schema tree,
//! live `EXPLAIN QUERY PLAN` index advisor, `open-file:` hot-loading for `.db`/`.csv`,
//! and MCP 2026-07-28 consent gating for mutating SQL statements.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::Context;
use nexa_sdk::core::InspectorCardData;
use nexa_sdk::gpui_host::{
    ContextualInspectorModel, LiveActionSpec, LiveChartPoint, LiveDataRow, LiveShellData,
    SelectionTarget, StatusBarJobCapsule, build_contextual_inspector,
};

use crate::advisor::{IndexAdviceReport, advise_query_indexes};
use crate::engine::{
    DataStudioEngine, QueryPage, SqlRiskClass, TableSchema, classify_sql, export_csv_rfc4180,
    quote_ident,
};

#[derive(Debug, Clone)]
pub struct QueryHistoryEntry {
    pub seq: usize,
    pub sql: String,
    pub row_count: usize,
    pub elapsed_ms: f64,
    pub status: String,
}

#[derive(Debug, Clone)]
pub enum SqlExecutionOutcome {
    Executed {
        row_count: usize,
        elapsed_ms: f64,
        advice_summary: String,
    },
    NeedsMcpConsent {
        sql: String,
    },
}

pub struct SqlWorkspaceState {
    pub engine: DataStudioEngine,
    pub source_label: String,
    pub source_path: Option<PathBuf>,
    pub schema: Vec<TableSchema>,
    pub selected_table_idx: usize,
    pub active_sql: String,
    pub last_page: QueryPage,
    pub last_advice: Option<IndexAdviceReport>,
    pub last_error: Option<String>,
    pub history: Vec<QueryHistoryEntry>,
    pub history_cursor: usize,
    pub pending_mutating_sql: Option<String>,
}

impl SqlWorkspaceState {
    pub fn new(
        engine: DataStudioEngine,
        source_label: String,
        source_path: Option<PathBuf>,
        initial_sql: Option<String>,
    ) -> anyhow::Result<Self> {
        let schema = engine.introspect_schema()?;
        let active_sql = match initial_sql {
            Some(q) => q,
            None => schema
                .first()
                .map(|t| format!("SELECT * FROM {} LIMIT 200", quote_ident(&t.name)))
                .unwrap_or_else(|| "SELECT sqlite_version() AS version".into()),
        };

        let mut ws = Self {
            engine,
            source_label,
            source_path,
            schema,
            selected_table_idx: 0,
            active_sql: active_sql.clone(),
            last_page: QueryPage {
                columns: Vec::new(),
                rows: Vec::new(),
            },
            last_advice: None,
            last_error: None,
            history: Vec::new(),
            history_cursor: 0,
            pending_mutating_sql: None,
        };
        let _ = ws.execute_sql(&active_sql);
        Ok(ws)
    }

    /// Hot-opens a `.db`/`.sqlite` database or imports an RFC-4180 `.csv` file in place.
    pub fn open_path(&mut self, path: &Path) -> anyhow::Result<String> {
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();

        if ext == "csv" {
            let mut eng = DataStudioEngine::open_in_memory()?;
            let csv_text = fs::read_to_string(path)
                .with_context(|| format!("failed to read CSV {}", path.display()))?;
            let table = path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("imported_csv")
                .replace('-', "_");
            let inserted = eng.import_csv(&table, &csv_text)?;
            self.engine = eng;
            self.source_label = format!("CSV: {}", path.display());
            self.source_path = Some(path.to_path_buf());
            self.schema = self.engine.introspect_schema()?;
            self.selected_table_idx = 0;
            let sql = format!("SELECT * FROM {} LIMIT 200", quote_ident(&table));
            let _ = self.execute_sql(&sql)?;
            Ok(format!("Imported {inserted} CSV rows into `{table}`"))
        } else {
            let eng = DataStudioEngine::open_file(path)
                .with_context(|| format!("failed to open SQLite {}", path.display()))?;
            self.engine = eng;
            self.source_label = format!("SQLite: {}", path.display());
            self.source_path = Some(path.to_path_buf());
            self.schema = self.engine.introspect_schema()?;
            self.selected_table_idx = 0;
            let sql = self
                .schema
                .first()
                .map(|t| format!("SELECT * FROM {} LIMIT 200", quote_ident(&t.name)))
                .unwrap_or_else(|| "SELECT sqlite_version() AS version".into());
            let _ = self.execute_sql(&sql)?;
            Ok(format!(
                "Opened SQLite `{}` ({} tables)",
                path.display(),
                self.schema.len()
            ))
        }
    }

    /// Executes SQL with automatic risk classification, timing, history, and EXPLAIN QUERY PLAN.
    pub fn execute_sql(&mut self, raw_sql: &str) -> anyhow::Result<SqlExecutionOutcome> {
        let sql = raw_sql.trim().to_string();
        if sql.is_empty() {
            anyhow::bail!("SQL query cannot be empty");
        }
        self.active_sql = sql.clone();

        if classify_sql(&sql) == SqlRiskClass::MutatingRequiresConsent {
            self.pending_mutating_sql = Some(sql.clone());
            self.last_error = Some("Awaiting MCP 2026-07-28 human approval for mutating SQL".into());
            self.push_history(&sql, 0, 0.0, "GATED_MCP");
            return Ok(SqlExecutionOutcome::NeedsMcpConsent { sql });
        }

        let started = Instant::now();
        match self.engine.query_read_only(&sql) {
            Ok(page) => {
                let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
                let row_count = page.rows.len();
                let advice = advise_query_indexes(self.engine.conn(), &sql).ok();
                let advice_summary = advice
                    .as_ref()
                    .and_then(|a| a.recommendations.first().cloned())
                    .unwrap_or_else(|| "Index plan OK".into());
                self.last_page = page;
                self.last_advice = advice;
                self.last_error = None;
                self.push_history(&sql, row_count, elapsed_ms, "OK");
                Ok(SqlExecutionOutcome::Executed {
                    row_count,
                    elapsed_ms,
                    advice_summary,
                })
            }
            Err(err) => {
                let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
                self.last_error = Some(err.to_string());
                self.push_history(&sql, 0, elapsed_ms, "SYNTAX_ERR");
                Err(err)
            }
        }
    }

    /// Executes a pending mutating SQL statement after MCP 2026-07-28 operator approval.
    pub fn approve_pending_mutating(&mut self) -> anyhow::Result<String> {
        let sql = self
            .pending_mutating_sql
            .take()
            .context("no pending mutating SQL statement")?;
        let started = Instant::now();
        let affected = self.engine.execute_approved_mutating(&sql)?;
        let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
        self.schema = self.engine.introspect_schema()?;
        self.last_error = None;
        self.push_history(&sql, affected, elapsed_ms, "APPROVED_WRITE");
        if let Some(t) = self.schema.get(self.selected_table_idx).or_else(|| self.schema.first()) {
            let refresh_sql = format!("SELECT * FROM {} LIMIT 200", quote_ident(&t.name));
            let _ = self.execute_sql(&refresh_sql);
        } else {
            self.last_page = QueryPage {
                columns: vec!["status".into()],
                rows: vec![vec![format!("Approved statement affected {affected} row(s)")]],
            };
        }
        Ok(format!(
            "MCP Approved: executed mutating SQL ({affected} row(s) affected in {elapsed_ms:.2} ms)"
        ))
    }

    pub fn deny_pending_mutating(&mut self) -> String {
        let sql = self.pending_mutating_sql.take().unwrap_or_default();
        self.push_history(&sql, 0, 0.0, "DENIED_MCP");
        self.last_error = Some("Operator denied mutating SQL via MCP gate".into());
        format!("MCP Denied: blocked `{sql}`")
    }

    /// Switches to the next table in the schema tree and queries it.
    pub fn cycle_next_table(&mut self) -> anyhow::Result<String> {
        if self.schema.is_empty() {
            anyhow::bail!("database contains no user tables");
        }
        self.selected_table_idx = (self.selected_table_idx + 1) % self.schema.len();
        let table_name = self.schema[self.selected_table_idx].name.clone();
        let sql = format!("SELECT * FROM {} LIMIT 200", quote_ident(&table_name));
        self.execute_sql(&sql)?;
        Ok(format!("Switched to table `{table_name}`"))
    }

    /// Switches to a specific table by name in the schema tree and queries it.
    pub fn select_table_by_name(&mut self, table_name: &str) -> anyhow::Result<String> {
        let clean = table_name.trim().trim_start_matches('▶').trim();
        let idx = self
            .schema
            .iter()
            .position(|t| t.name == clean)
            .with_context(|| format!("table `{clean}` not found in schema"))?;
        self.selected_table_idx = idx;
        let sql = format!("SELECT * FROM {} LIMIT 200", quote_ident(clean));
        self.execute_sql(&sql)?;
        Ok(format!("Switched to table `{clean}`"))
    }

    /// Recalls the previous SQL query from history.
    pub fn recall_previous_query(&mut self) -> anyhow::Result<String> {
        if self.history.is_empty() {
            anyhow::bail!("query history is empty");
        }
        if self.history_cursor == 0 {
            self.history_cursor = self.history.len().saturating_sub(1);
        } else {
            self.history_cursor = self.history_cursor.saturating_sub(1);
        }
        let sql = self.history[self.history_cursor].sql.clone();
        self.active_sql = sql.clone();
        Ok(sql)
    }

    /// Exports the active result grid to an RFC-4180 CSV file in temp_dir.
    pub fn export_active_csv_file(&self) -> anyhow::Result<PathBuf> {
        let csv = export_csv_rfc4180(&self.last_page);
        let out = std::env::temp_dir().join("nexa-data-studio-export.csv");
        fs::write(&out, csv)?;
        Ok(out)
    }

    fn push_history(&mut self, sql: &str, row_count: usize, elapsed_ms: f64, status: &str) {
        let seq = self.history.len() + 1;
        self.history.push(QueryHistoryEntry {
            seq,
            sql: sql.to_string(),
            row_count,
            elapsed_ms,
            status: status.to_string(),
        });
        if self.history.len() > 64 {
            self.history.remove(0);
        }
        self.history_cursor = self.history.len().saturating_sub(1);
    }

    /// Projects current SQL result grid, schema tree, index advisor, and history to GPUI `LiveShellData`.
    pub fn build_live_shell_data(&self) -> LiveShellData {
        let cols_header = if self.last_page.columns.is_empty() {
            "No columns".to_string()
        } else {
            self.last_page.columns.join("  |  ")
        };

        let rows: Vec<LiveDataRow> = self
            .last_page
            .rows
            .iter()
            .enumerate()
            .map(|(idx, r)| {
                let first_col = r.first().cloned().unwrap_or_default();
                let rest = r
                    .iter()
                    .skip(1)
                    .zip(self.last_page.columns.iter().skip(1))
                    .map(|(val, col)| format!("{col}={val}"))
                    .collect::<Vec<_>>()
                    .join("  ·  ");
                LiveDataRow {
                    key: format!("#{:04}", idx + 1),
                    label: first_col,
                    value: if rest.is_empty() {
                        r.first().cloned().unwrap_or_default()
                    } else {
                        rest
                    },
                    tag: Some(format!("{} cols", r.len())),
                    highlight: idx == 0,
                }
            })
            .collect();

        let mut inspector_cards = Vec::new();
        // 1. Schema Tree card
        let schema_rows: Vec<(String, String)> = if self.schema.is_empty() {
            vec![("Tables".into(), "(empty database)".into())]
        } else {
            self.schema
                .iter()
                .enumerate()
                .map(|(i, t)| {
                    let marker = if i == self.selected_table_idx { "▶ " } else { "  " };
                    (
                        format!("{marker}{}", t.name),
                        format!("{} rows · [{}]", t.row_count, t.columns.join(", ")),
                    )
                })
                .collect()
        };
        inspector_cards.push(InspectorCardData {
            id: "schema-tree".into(),
            title: "SCHEMA TREE".into(),
            badge: format!("{} TABLES", self.schema.len()),
            priority: 120,
            rows: schema_rows,
        });

        // 2. EXPLAIN QUERY PLAN & Index Advisor card
        if let Some(ref adv) = self.last_advice {
            let mut adv_rows = Vec::new();
            for (i, line) in adv.plan_lines.iter().take(4).enumerate() {
                adv_rows.push((format!("Plan #{i}"), line.clone()));
            }
            for (i, rec) in adv.recommendations.iter().take(3).enumerate() {
                adv_rows.push((format!("Advice #{i}"), rec.clone()));
            }
            inspector_cards.push(InspectorCardData {
                id: "query-advisor".into(),
                title: "EXPLAIN & INDEX ADVISOR".into(),
                badge: if adv.full_table_scans.is_empty() {
                    "INDEXED".into()
                } else {
                    format!("{} SCAN", adv.full_table_scans.len())
                },
                priority: 110,
                rows: adv_rows,
            });
        }

        // 3. Query History card
        let hist_rows: Vec<(String, String)> = self
            .history
            .iter()
            .rev()
            .take(5)
            .map(|h| {
                let short_sql: String = h.sql.chars().take(42).collect();
                (
                    format!("#{} [{}]", h.seq, h.status),
                    format!("{short_sql} ({} rows · {:.1}ms)", h.row_count, h.elapsed_ms),
                )
            })
            .collect();
        inspector_cards.push(InspectorCardData {
            id: "query-history".into(),
            title: "QUERY HISTORY".into(),
            badge: format!("{} RUNS", self.history.len()),
            priority: 90,
            rows: hist_rows,
        });

        // Chart points: table row counts distribution
        let chart_points: Vec<LiveChartPoint> = self
            .schema
            .iter()
            .map(|t| LiveChartPoint {
                label: t.name.clone(),
                value: t.row_count as f64,
            })
            .collect();

        let src_cli = self
            .source_path
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "sample.db".into());
        let active_tbl = self.schema.get(self.selected_table_idx);
        let contextual_inspector: ContextualInspectorModel = build_contextual_inspector(
            &SelectionTarget::SqlTable {
                db_path: src_cli,
                table_name: active_tbl
                    .map(|t| t.name.clone())
                    .unwrap_or_else(|| "query".into()),
                row_count: active_tbl
                    .map(|t| t.row_count.max(0) as u64)
                    .unwrap_or(self.last_page.rows.len() as u64),
                indexed_columns: self.last_page.columns.clone(),
            },
        );

        let mut logs = vec![
            format!("[data-studio] SQL: {}", self.active_sql),
            format!(
                "[data-studio] Grid: {} rows × {} cols | Columns: {}",
                self.last_page.rows.len(),
                self.last_page.columns.len(),
                cols_header
            ),
        ];
        if let Some(ref err) = self.last_error {
            logs.push(format!("[data-studio] WARN/ERR: {err}"));
        }

        let status_badge = if self.last_error.is_some() {
            "SQL GATE / ERROR".into()
        } else {
            format!("SQLITE GA · {} ROWS", self.last_page.rows.len())
        };

        LiveShellData {
            header_subtitle: format!("{} · {} table(s)", self.source_label, self.schema.len()),
            status_badge,
            tab_titles: vec![
                self.schema
                    .get(self.selected_table_idx)
                    .map(|t| format!("Grid: {} ({})", t.name, self.last_page.rows.len()))
                    .unwrap_or_else(|| "SQL Result Grid".into()),
                format!("Schema Tree ({})", self.schema.len()),
                "EXPLAIN Advisor".into(),
            ],
            actions: vec![
                LiveActionSpec {
                    id: "run-sql".into(),
                    label: "Run SQL (Enter)".into(),
                    primary: true,
                },
                LiveActionSpec {
                    id: "next-table".into(),
                    label: "Next Table".into(),
                    primary: false,
                },
                LiveActionSpec {
                    id: "prev-history".into(),
                    label: "Prev Query".into(),
                    primary: false,
                },
                LiveActionSpec {
                    id: "export-csv".into(),
                    label: "Export CSV".into(),
                    primary: false,
                },
                LiveActionSpec {
                    id: "test-drop-gate".into(),
                    label: "Test DROP (MCP)".into(),
                    primary: false,
                },
            ],
            filter_query: String::new(),
            chart_title: if chart_points.len() >= 2 {
                Some("TABLE ROW DISTRIBUTION".into())
            } else {
                None
            },
            chart_badge: if chart_points.len() >= 2 {
                Some(format!("{} TABLES", chart_points.len()))
            } else {
                None
            },
            waveform_summary: Some(format!("Columns: {cols_header}")),
            oscilloscope: None,
            hex_disasm_link: None,
            mail_suite: None,
            chart_points,
            rows,
            selected_row: if self.last_page.rows.is_empty() {
                None
            } else {
                Some(0)
            },
            contextual_inspector: Some(contextual_inspector),
            active_job: Some(StatusBarJobCapsule {
                job_id: "sql-engine".into(),
                label: format!("SQL Ready · {} rows", self.last_page.rows.len()),
                progress_ratio: 1.0,
                eta_ms: None,
                cancellable: false,
            }),
            undo_action_id: Some("prev-history".into()),
            connection_target: self.active_sql.clone(),
            auto_poll_action_id: Some("run-sql".into()),
            pending_approval_prompt: None,
            inspector_cards,
            bottom_log_lines: logs,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sql_workspace_executes_queries_tracks_history_and_gates_mutating_sql() {
        let mut eng = DataStudioEngine::open_in_memory().unwrap();
        eng.import_csv(
            "meters",
            "id,voltage,status\nM1,220.4,OK\nM2,221.0,OK\nM3,218.5,WARN\n",
        )
        .unwrap();
        let mut ws = SqlWorkspaceState::new(eng, "In-Memory".into(), None, None).unwrap();
        assert_eq!(ws.last_page.rows.len(), 3);
        assert!(ws.last_advice.is_some());
        assert_eq!(ws.history.len(), 1);

        // Mutating SQL must pause for MCP consent
        let outcome = ws
            .execute_sql("DELETE FROM meters WHERE id = 'M3'")
            .unwrap();
        assert!(matches!(outcome, SqlExecutionOutcome::NeedsMcpConsent { .. }));
        assert!(ws.pending_mutating_sql.is_some());

        // Approving executes the write and refreshes rows
        let msg = ws.approve_pending_mutating().unwrap();
        assert!(msg.contains("1 row(s) affected"));
        assert_eq!(ws.last_page.rows.len(), 2);

        // Syntax error records history & error feedback
        assert!(ws.execute_sql("SELECT FROM broken_syntax").is_err());
        assert!(ws.last_error.is_some());

        // LiveShellData exposes virtualized rows, schema tree, advisor, and SQL target
        let live = ws.build_live_shell_data();
        assert_eq!(live.auto_poll_action_id.as_deref(), Some("run-sql"));
        assert!(live.inspector_cards.iter().any(|c| c.id == "schema-tree"));
        assert!(live.inspector_cards.iter().any(|c| c.id == "query-advisor"));
    }
}
