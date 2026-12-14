//! Local-first SQLite Hybrid Search Engine: FTS5 (BM25) + Dense Vector Cosine + Reciprocal Rank Fusion (RRF).
//!
//! Zero Docker, zero Postgres, zero Python: stores both full-text FTS5 indices and normalized
//! 128-dimensional float32 embeddings inside a single local SQLite file, fusing lexical BM25
//! hits with semantic vector similarity via `RRF(k = 60)`.

use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;

pub const DEFAULT_EMBEDDING_DIM: usize = 128;
pub const RRF_K: f32 = 60.0;

/// Single fused hybrid search hit returned by [`HybridSearchIndex::search_hybrid`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HybridSearchHit {
    pub doc_id: String,
    pub title: String,
    pub snippet: String,
    pub rrf_score: f32,
    pub bm25_rank: Option<usize>,
    pub vector_rank: Option<usize>,
    pub cosine_similarity: f32,
}

/// Deterministic, zero-dependency 128-dim character-trigram + word-token normalized embedding
/// projector for offline local-first semantic similarity (callers with an ONNX/SLM embedder can
/// pass external vectors directly to [`HybridSearchIndex::upsert_with_embedding`]).
pub fn embed_text_128d(text: &str) -> [f32; DEFAULT_EMBEDDING_DIM] {
    let mut vec = [0.0_f32; DEFAULT_EMBEDDING_DIM];
    let lower = text.to_ascii_lowercase();

    // 1. Word-level hashed features (higher weight for semantic vocabulary overlap)
    for token in lower.split(|c: char| !c.is_alphanumeric()).filter(|t| t.len() >= 2) {
        let h = fnv1a_32(token.as_bytes());
        let idx = (h as usize) % DEFAULT_EMBEDDING_DIM;
        let sign = if (h >> 31) == 0 { 1.0_f32 } else { -1.0_f32 };
        vec[idx] += 2.0 * sign;

        // 2. Character 3-grams for morphological / fuzzy stem matching
        let bytes = token.as_bytes();
        if bytes.len() >= 3 {
            for win in bytes.windows(3) {
                let gh = fnv1a_32(win);
                let gidx = (gh as usize) % DEFAULT_EMBEDDING_DIM;
                let gsign = if (gh >> 31) == 0 { 1.0_f32 } else { -1.0_f32 };
                vec[gidx] += 0.65 * gsign;
            }
        }
    }

    // L2-normalize to unit sphere
    let norm = vec.iter().map(|v| v * v).sum::<f32>().sqrt();
    if norm > 1e-6 {
        for v in &mut vec {
            *v /= norm;
        }
    }
    vec
}

fn fnv1a_32(bytes: &[u8]) -> u32 {
    let mut h: u32 = 0x811c_9dc5;
    for &b in bytes {
        h ^= u32::from(b);
        h = h.wrapping_mul(0x0100_0193);
    }
    h
}

fn encode_f32_le(v: &[f32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(v.len() * 4);
    for &f in v {
        out.extend_from_slice(&f.to_le_bytes());
    }
    out
}

fn decode_f32_le(bytes: &[u8]) -> Vec<f32> {
    bytes
        .chunks_exact(4)
        .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect()
}

pub fn cosine_similarity(a: &[f32], b: &[f32]) -> f32 {
    let len = a.len().min(b.len());
    if len == 0 {
        return 0.0;
    }
    let mut dot = 0.0_f32;
    let mut na = 0.0_f32;
    let mut nb = 0.0_f32;
    for i in 0..len {
        dot += a[i] * b[i];
        na += a[i] * a[i];
        nb += b[i] * b[i];
    }
    let denom = na.sqrt() * nb.sqrt();
    if denom > 1e-6 { dot / denom } else { 0.0 }
}

/// Sanitize arbitrary user search text into a safe SQLite FTS5 `MATCH` expression.
fn sanitize_fts5_query(query: &str) -> String {
    let terms: Vec<String> = query
        .split(|c: char| !c.is_alphanumeric())
        .filter(|t| !t.is_empty())
        .map(|t| format!("\"{t}\""))
        .collect();
    terms.join(" OR ")
}

/// Single-file SQLite FTS5 + dense vector hybrid search index.
pub struct HybridSearchIndex {
    conn: Connection,
}

impl HybridSearchIndex {
    pub fn open(path: impl AsRef<Path>) -> anyhow::Result<Self> {
        let conn = Connection::open(path)?;
        Self::init(conn)
    }

    pub fn open_in_memory() -> anyhow::Result<Self> {
        let conn = Connection::open_in_memory()?;
        Self::init(conn)
    }

    fn init(conn: Connection) -> anyhow::Result<Self> {
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             CREATE TABLE IF NOT EXISTS hybrid_docs (
                 doc_id TEXT PRIMARY KEY,
                 title TEXT NOT NULL,
                 body TEXT NOT NULL,
                 embedding BLOB NOT NULL
             );
             CREATE VIRTUAL TABLE IF NOT EXISTS hybrid_fts USING fts5(
                 doc_id UNINDEXED,
                 title,
                 body
             );",
        )?;
        Ok(Self { conn })
    }

    /// Indexes a document using the built-in deterministic 128-dim local embedder.
    pub fn upsert(&self, doc_id: &str, title: &str, body: &str) -> anyhow::Result<()> {
        let combined = format!("{title} {body}");
        let emb = embed_text_128d(&combined);
        self.upsert_with_embedding(doc_id, title, body, &emb)
    }

    /// Indexes a document with a caller-supplied dense embedding (e.g., from an ONNX/SLM model).
    pub fn upsert_with_embedding(
        &self,
        doc_id: &str,
        title: &str,
        body: &str,
        embedding: &[f32],
    ) -> anyhow::Result<()> {
        let blob = encode_f32_le(embedding);
        self.conn.execute(
            "INSERT INTO hybrid_docs(doc_id, title, body, embedding)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(doc_id) DO UPDATE SET title=excluded.title, body=excluded.body, embedding=excluded.embedding",
            params![doc_id, title, body, blob],
        )?;
        self.conn.execute("DELETE FROM hybrid_fts WHERE doc_id = ?1", params![doc_id])?;
        self.conn.execute(
            "INSERT INTO hybrid_fts(doc_id, title, body) VALUES (?1, ?2, ?3)",
            params![doc_id, title, body],
        )?;
        Ok(())
    }

    /// Executes FTS5 BM25 + dense vector cosine search and fuses rankings via `RRF(k=60)`.
    pub fn search_hybrid(&self, query: &str, limit: usize) -> anyhow::Result<Vec<HybridSearchHit>> {
        let q_emb = embed_text_128d(query);
        self.search_hybrid_with_embedding(query, &q_emb, limit)
    }

    pub fn search_hybrid_with_embedding(
        &self,
        query: &str,
        query_embedding: &[f32],
        limit: usize,
    ) -> anyhow::Result<Vec<HybridSearchHit>> {
        let mut bm25_ranks: HashMap<String, usize> = HashMap::new();
        let fts_expr = sanitize_fts5_query(query);
        if !fts_expr.is_empty() {
            let mut stmt = self.conn.prepare(
                "SELECT doc_id FROM hybrid_fts WHERE hybrid_fts MATCH ?1 ORDER BY bm25(hybrid_fts) LIMIT ?2",
            )?;
            let rows = stmt.query_map(params![fts_expr, (limit.max(1) * 4) as i64], |r| {
                r.get::<_, String>(0)
            })?;
            for (rank, row) in rows.flatten().enumerate() {
                bm25_ranks.insert(row, rank + 1);
            }
        }

        // Dense cosine scan over local SQLite embeddings
        let mut doc_meta: HashMap<String, (String, String, f32)> = HashMap::new();
        let mut vec_scored: Vec<(String, f32)> = Vec::new();
        {
            let mut stmt = self
                .conn
                .prepare("SELECT doc_id, title, body, embedding FROM hybrid_docs")?;
            let rows = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, Vec<u8>>(3)?,
                ))
            })?;
            for row in rows.flatten() {
                let (id, title, body, blob) = row;
                let emb = decode_f32_le(&blob);
                let sim = cosine_similarity(query_embedding, &emb);
                doc_meta.insert(id.clone(), (title, body, sim));
                if sim > 0.05 {
                    vec_scored.push((id, sim));
                }
            }
        }
        vec_scored.sort_by(|a, b| b.1.total_cmp(&a.1));
        let mut vec_ranks: HashMap<String, usize> = HashMap::new();
        for (rank, (id, _)) in vec_scored.iter().take(limit.max(1) * 4).enumerate() {
            vec_ranks.insert(id.clone(), rank + 1);
        }

        let mut hits = Vec::new();
        for (doc_id, (title, body, sim)) in doc_meta {
            let b_rank = bm25_ranks.get(&doc_id).copied();
            let v_rank = vec_ranks.get(&doc_id).copied();
            if b_rank.is_none() && v_rank.is_none() {
                continue;
            }
            let mut rrf = 0.0_f32;
            if let Some(r) = b_rank {
                rrf += 1.0 / (RRF_K + r as f32);
            }
            if let Some(r) = v_rank {
                rrf += 1.0 / (RRF_K + r as f32);
            }
            let snippet: String = body.chars().take(120).collect();
            hits.push(HybridSearchHit {
                doc_id,
                title,
                snippet,
                rrf_score: rrf,
                bm25_rank: b_rank,
                vector_rank: v_rank,
                cosine_similarity: sim,
            });
        }

        hits.sort_by(|a, b| b.rrf_score.total_cmp(&a.rrf_score));
        hits.truncate(limit);
        Ok(hits)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hybrid_search_fuses_fts5_bm25_and_vector_cosine_via_rrf() {
        let idx = HybridSearchIndex::open_in_memory().unwrap();
        idx.upsert(
            "m1",
            "DL/T645 Feeder Voltage Alert",
            "Substation feeder #04 steady at 220.4V RMS 50Hz with zero CRC faults.",
        )
        .unwrap();
        idx.upsert(
            "m2",
            "Rust Native Desktop Memory Benchmark",
            "Zero-WebView GPUI rendering keeps idle working set under 5 MB on Windows.",
        )
        .unwrap();
        idx.upsert(
            "m3",
            "Weekly Lunch Menu",
            "Pasta, salad, and espresso available in cafeteria.",
        )
        .unwrap();

        let hits = idx.search_hybrid("feeder voltage 220V", 5).unwrap();
        assert!(!hits.is_empty());
        assert_eq!(hits[0].doc_id, "m1");
        assert!(hits[0].bm25_rank.is_some());
        assert!(hits[0].vector_rank.is_some());
        assert!(hits[0].rrf_score > 0.03);

        // Pure morphological/semantic query that still ranks m2 first via vector trigrams
        let sem_hits = idx.search_hybrid("gpui memory benchmark", 5).unwrap();
        assert_eq!(sem_hits[0].doc_id, "m2");
    }
}
