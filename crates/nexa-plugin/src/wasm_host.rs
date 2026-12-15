//! WASM Component Model plugin contract, sandbox policy, preflight validator,
//! and embedded pure-Rust fuel-metered WebAssembly bytecode interpreter.
//!
//! Aligns with `wit/nexa-plugin.wit` (`nexa:plugin@0.3.0`). Supports real `.wasm`
//! MVP binary parsing (`Type`, `Function`, `Export`, `Code` sections) and deterministic
//! fuel-metered execution of exported `i32` functions with zero external dependencies.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use thiserror::Error;

use crate::Capability;

pub const WASM_MAGIC: [u8; 4] = [0x00, b'a', b's', b'm'];
const MAX_EXTRA_LOCALS: usize = 10_000;

#[derive(Debug, Error)]
pub enum WasmHostError {
    #[error("failed to read WASM component `{0}`: {1}")]
    ReadFailed(PathBuf, String),
    #[error("invalid WASM binary header in `{0}`")]
    InvalidMagic(PathBuf),
    #[error("WASM component size {actual_bytes} exceeds policy limit {max_bytes}")]
    ModuleTooLarge { actual_bytes: usize, max_bytes: usize },
    #[error("capability `{0:?}` denied by WASM sandbox policy")]
    CapabilityDenied(Capability),
    #[error("exported function `{0}` not found in WASM module")]
    ExportNotFound(String),
    #[error("WASM fuel exhausted (limit: {0})")]
    FuelExhausted(u64),
    #[error("WASM execution failed: {0}")]
    ExecutionFailed(String),
}

/// Resource and capability limits enforced on a sandboxed WASM Component plugin.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct WasmSandboxPolicy {
    pub max_module_bytes: usize,
    pub max_linear_memory_bytes: usize,
    pub max_fuel_per_call: u64,
    pub allowed_capabilities: HashSet<Capability>,
}

impl Default for WasmSandboxPolicy {
    fn default() -> Self {
        let mut allowed = HashSet::new();
        allowed.insert(Capability::DockPanelMount);
        allowed.insert(Capability::ClipboardRead);
        Self {
            max_module_bytes: 16 * 1024 * 1024,
            max_linear_memory_bytes: 64 * 1024 * 1024,
            max_fuel_per_call: 50_000_000,
            allowed_capabilities: allowed,
        }
    }
}

/// Validated metadata for a discovered `.wasm` component module.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct WasmComponentDescriptor {
    pub plugin_id: String,
    pub module_path: PathBuf,
    pub wit_world: String,
    pub size_bytes: usize,
    pub capabilities: Vec<Capability>,
}

/// Trait implemented by concrete WASM runtimes (pure-Rust VM or Wasmtime backend).
pub trait WasmComponentExecutor: Send + Sync {
    fn invoke(
        &self,
        descriptor: &WasmComponentDescriptor,
        command_id: &str,
        payload: &Value,
    ) -> Result<Value, WasmHostError>;
}

/// Validates already-read WASM component bytes and requested capabilities against `WasmSandboxPolicy`.
pub fn validate_wasm_bytes(
    plugin_id: impl Into<String>,
    module_path: impl AsRef<Path>,
    bytes: &[u8],
    requested_capabilities: &[Capability],
    policy: &WasmSandboxPolicy,
) -> Result<WasmComponentDescriptor, WasmHostError> {
    let path = module_path.as_ref().to_path_buf();
    if bytes.get(..4) != Some(&WASM_MAGIC) {
        return Err(WasmHostError::InvalidMagic(path));
    }
    if bytes.len() > policy.max_module_bytes {
        return Err(WasmHostError::ModuleTooLarge {
            actual_bytes: bytes.len(),
            max_bytes: policy.max_module_bytes,
        });
    }
    for cap in requested_capabilities {
        if !policy.allowed_capabilities.contains(cap) {
            return Err(WasmHostError::CapabilityDenied(cap.clone()));
        }
    }
    Ok(WasmComponentDescriptor {
        plugin_id: plugin_id.into(),
        module_path: path,
        wit_world: "nexa:plugin/nexa-plugin@0.3.0".into(),
        size_bytes: bytes.len(),
        capabilities: requested_capabilities.to_vec(),
    })
}

/// Validates a WASM component binary and its requested capabilities against `WasmSandboxPolicy`.
pub fn validate_wasm_component(
    plugin_id: impl Into<String>,
    module_path: impl AsRef<Path>,
    requested_capabilities: &[Capability],
    policy: &WasmSandboxPolicy,
) -> Result<WasmComponentDescriptor, WasmHostError> {
    let path = module_path.as_ref().to_path_buf();
    let bytes =
        fs::read(&path).map_err(|e| WasmHostError::ReadFailed(path.clone(), e.to_string()))?;
    validate_wasm_bytes(plugin_id, path, &bytes, requested_capabilities, policy)
}

/// Pure-Rust fuel-metered WebAssembly MVP interpreter for sandboxed plugin execution.
pub struct PureRustWasmExecutor {
    policy: WasmSandboxPolicy,
}

impl PureRustWasmExecutor {
    pub fn new(policy: WasmSandboxPolicy) -> Self {
        Self { policy }
    }

    pub fn call_i32_export(
        &self,
        wasm_bytes: &[u8],
        export_name: &str,
        args: &[i32],
    ) -> Result<i32, WasmHostError> {
        let module = parse_wasm_module(wasm_bytes)?;
        let &func_idx = module
            .exports
            .get(export_name)
            .ok_or_else(|| WasmHostError::ExportNotFound(export_name.to_string()))?;
        let (extra_locals, body) = module
            .bodies
            .get(func_idx)
            .ok_or_else(|| WasmHostError::ExecutionFailed("missing function body".into()))?;
        let mut memory = vec![0u8; 65_536];
        execute_wasm_body(body, args, *extra_locals, &mut memory, self.policy.max_fuel_per_call)
    }

    /// Loads `input` at linear memory offset `0` and invokes `export_name(ptr=0, len=input.len())`.
    pub fn call_bytes_export(
        &self,
        wasm_bytes: &[u8],
        export_name: &str,
        input: &[u8],
    ) -> Result<i32, WasmHostError> {
        let mem_size = input.len().max(65_536).min(self.policy.max_linear_memory_bytes);
        if input.len() > mem_size {
            return Err(WasmHostError::ExecutionFailed(
                "input buffer exceeds WASM sandbox linear memory limit".into(),
            ));
        }
        let module = parse_wasm_module(wasm_bytes)?;
        let &func_idx = module
            .exports
            .get(export_name)
            .ok_or_else(|| WasmHostError::ExportNotFound(export_name.to_string()))?;
        let (extra_locals, body) = module
            .bodies
            .get(func_idx)
            .ok_or_else(|| WasmHostError::ExecutionFailed("missing function body".into()))?;
        let mut memory = vec![0u8; mem_size];
        memory[..input.len()].copy_from_slice(input);
        execute_wasm_body(
            body,
            &[0i32, input.len() as i32],
            *extra_locals,
            &mut memory,
            self.policy.max_fuel_per_call,
        )
    }
}

impl WasmComponentExecutor for PureRustWasmExecutor {
    fn invoke(
        &self,
        descriptor: &WasmComponentDescriptor,
        command_id: &str,
        payload: &Value,
    ) -> Result<Value, WasmHostError> {
        let bytes = fs::read(&descriptor.module_path).map_err(|e| {
            WasmHostError::ReadFailed(descriptor.module_path.clone(), e.to_string())
        })?;
        let args: Vec<i32> = payload
            .get("args")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_i64().map(|n| n as i32))
                    .collect()
            })
            .unwrap_or_default();
        let out = self.call_i32_export(&bytes, command_id, &args)?;
        Ok(json!({ "result": out }))
    }
}

struct ParsedWasmModule {
    exports: HashMap<String, usize>,
    bodies: Vec<(usize, Vec<u8>)>,
}

fn read_leb_u32(bytes: &[u8], pos: &mut usize) -> Result<u32, WasmHostError> {
    let mut result = 0u32;
    let mut shift = 0u32;
    loop {
        let b = *bytes
            .get(*pos)
            .ok_or_else(|| WasmHostError::ExecutionFailed("unexpected EOF in u32 LEB128".into()))?;
        *pos += 1;
        result |= ((b & 0x7f) as u32) << shift;
        if (b & 0x80) == 0 {
            return Ok(result);
        }
        shift += 7;
        if shift >= 35 {
            return Err(WasmHostError::ExecutionFailed("LEB128 overflow".into()));
        }
    }
}

fn read_leb_i32(bytes: &[u8], pos: &mut usize) -> Result<i32, WasmHostError> {
    let mut result = 0i32;
    let mut shift = 0u32;
    let mut byte;
    loop {
        byte = *bytes
            .get(*pos)
            .ok_or_else(|| WasmHostError::ExecutionFailed("unexpected EOF in i32 LEB128".into()))?;
        *pos += 1;
        result |= ((byte & 0x7f) as i32) << shift;
        shift += 7;
        if (byte & 0x80) == 0 {
            break;
        }
        if shift >= 35 {
            return Err(WasmHostError::ExecutionFailed("signed LEB128 overflow".into()));
        }
    }
    if shift < 32 && (byte & 0x40) != 0 {
        result |= !0i32 << shift;
    }
    Ok(result)
}

fn parse_wasm_module(bytes: &[u8]) -> Result<ParsedWasmModule, WasmHostError> {
    if bytes.len() < 8 || bytes.get(..4) != Some(&WASM_MAGIC) {
        return Err(WasmHostError::ExecutionFailed("invalid WASM header".into()));
    }
    let mut pos = 8usize;
    let mut exports = HashMap::new();
    let mut bodies = Vec::new();

    while pos < bytes.len() {
        let section_id = *bytes
            .get(pos)
            .ok_or_else(|| WasmHostError::ExecutionFailed("unexpected EOF reading section id".into()))?;
        pos = pos
            .checked_add(1)
            .ok_or_else(|| WasmHostError::ExecutionFailed("WASM offset overflow".into()))?;
        let section_len = read_leb_u32(bytes, &mut pos)? as usize;
        let section_end = pos
            .checked_add(section_len)
            .ok_or_else(|| WasmHostError::ExecutionFailed("WASM section length overflow".into()))?;
        let section_bytes = bytes
            .get(pos..section_end)
            .ok_or_else(|| WasmHostError::ExecutionFailed("truncated WASM section".into()))?;
        let mut sec_pos = 0usize;
        match section_id {
            7 => {
                // Export section
                let count = read_leb_u32(section_bytes, &mut sec_pos)?;
                for _ in 0..count {
                    let name_len = read_leb_u32(section_bytes, &mut sec_pos)? as usize;
                    let name_end = sec_pos
                        .checked_add(name_len)
                        .ok_or_else(|| WasmHostError::ExecutionFailed("export name length overflow".into()))?;
                    let name_slice = section_bytes
                        .get(sec_pos..name_end)
                        .ok_or_else(|| WasmHostError::ExecutionFailed("truncated export name".into()))?;
                    let name = std::str::from_utf8(name_slice)
                        .map_err(|_| WasmHostError::ExecutionFailed("invalid export UTF-8".into()))?
                        .to_string();
                    sec_pos = name_end;
                    let kind = *section_bytes
                        .get(sec_pos)
                        .ok_or_else(|| WasmHostError::ExecutionFailed("truncated export kind".into()))?;
                    sec_pos = sec_pos
                        .checked_add(1)
                        .ok_or_else(|| WasmHostError::ExecutionFailed("export offset overflow".into()))?;
                    let idx = read_leb_u32(section_bytes, &mut sec_pos)? as usize;
                    if kind == 0x00 {
                        exports.insert(name, idx);
                    }
                }
            }
            10 => {
                // Code section
                let count = read_leb_u32(section_bytes, &mut sec_pos)?;
                for _ in 0..count {
                    let body_len = read_leb_u32(section_bytes, &mut sec_pos)? as usize;
                    let body_end = sec_pos
                        .checked_add(body_len)
                        .ok_or_else(|| WasmHostError::ExecutionFailed("function body length overflow".into()))?;
                    let body_slice = section_bytes
                        .get(sec_pos..body_end)
                        .ok_or_else(|| WasmHostError::ExecutionFailed("truncated function body".into()))?;
                    let mut body_pos = 0usize;
                    let local_decl_count = read_leb_u32(body_slice, &mut body_pos)?;
                    let mut extra_locals = 0usize;
                    for _ in 0..local_decl_count {
                        let n = read_leb_u32(body_slice, &mut body_pos)? as usize;
                        extra_locals = extra_locals
                            .checked_add(n)
                            .ok_or_else(|| WasmHostError::ExecutionFailed("local count overflow".into()))?;
                        if extra_locals > MAX_EXTRA_LOCALS {
                            return Err(WasmHostError::ExecutionFailed(format!(
                                "excessive WASM locals ({extra_locals} > {MAX_EXTRA_LOCALS})"
                            )));
                        }
                        if body_slice.get(body_pos).is_none() {
                            return Err(WasmHostError::ExecutionFailed("truncated local valtype".into()));
                        }
                        body_pos += 1; // valtype
                    }
                    let code_slice = body_slice
                        .get(body_pos..)
                        .ok_or_else(|| WasmHostError::ExecutionFailed("invalid function body bounds".into()))?;
                    bodies.push((extra_locals, code_slice.to_vec()));
                    sec_pos = body_end;
                }
            }
            _ => {}
        }
        pos = section_end;
    }

    Ok(ParsedWasmModule { exports, bodies })
}

#[derive(Debug, Clone, Copy)]
enum ControlKind {
    Block,
    Loop,
}

#[derive(Debug, Clone, Copy)]
struct ControlFrame {
    kind: ControlKind,
    start_pc: usize,
    end_pc: usize,
}

/// Pre-scans structured `block`/`loop`/`end` matching positions for O(1) branch jumps.
fn find_matching_end(code: &[u8], start_pc: usize) -> Result<usize, WasmHostError> {
    let mut pc = start_pc;
    let mut depth = 1usize;
    while pc < code.len() {
        let op = code[pc];
        pc += 1;
        match op {
            0x02 | 0x03 => {
                // block / loop with blocktype byte
                if pc >= code.len() {
                    return Err(WasmHostError::ExecutionFailed("truncated blocktype".into()));
                }
                pc += 1;
                depth += 1;
            }
            0x0b => {
                depth -= 1;
                if depth == 0 {
                    return Ok(pc);
                }
            }
            0x0c | 0x0d | 0x20 | 0x21 | 0x22 => {
                let _ = read_leb_u32(code, &mut pc)?;
            }
            0x2d | 0x3a => {
                // memarg: align + offset
                let _ = read_leb_u32(code, &mut pc)?;
                let _ = read_leb_u32(code, &mut pc)?;
            }
            0x41 => {
                let _ = read_leb_i32(code, &mut pc)?;
            }
            _ => {}
        }
    }
    Err(WasmHostError::ExecutionFailed("unterminated block/loop".into()))
}

fn execute_wasm_body(
    code: &[u8],
    args: &[i32],
    extra_locals: usize,
    memory: &mut [u8],
    max_fuel: u64,
) -> Result<i32, WasmHostError> {
    if extra_locals > MAX_EXTRA_LOCALS {
        return Err(WasmHostError::ExecutionFailed(format!(
            "excessive WASM locals ({extra_locals} > {MAX_EXTRA_LOCALS})"
        )));
    }
    let total_locals = args
        .len()
        .checked_add(extra_locals)
        .ok_or_else(|| WasmHostError::ExecutionFailed("locals count overflow".into()))?;
    let mut locals = Vec::with_capacity(total_locals);
    locals.extend_from_slice(args);
    locals.resize(total_locals, 0i32);

    let mut stack: Vec<i32> = Vec::new();
    let mut ctrl: Vec<ControlFrame> = Vec::new();
    let mut pc = 0usize;
    let mut fuel_used = 0u64;

    let pop = |st: &mut Vec<i32>| -> Result<i32, WasmHostError> {
        st.pop()
            .ok_or_else(|| WasmHostError::ExecutionFailed("stack underflow".into()))
    };

    while pc < code.len() {
        fuel_used += 1;
        if fuel_used > max_fuel {
            return Err(WasmHostError::FuelExhausted(max_fuel));
        }
        let op = code[pc];
        pc += 1;
        match op {
            0x02 => {
                // block
                let _bt = *code
                    .get(pc)
                    .ok_or_else(|| WasmHostError::ExecutionFailed("truncated block".into()))?;
                pc += 1;
                let end_pc = find_matching_end(code, pc)?;
                ctrl.push(ControlFrame {
                    kind: ControlKind::Block,
                    start_pc: pc,
                    end_pc,
                });
            }
            0x03 => {
                // loop
                let _bt = *code
                    .get(pc)
                    .ok_or_else(|| WasmHostError::ExecutionFailed("truncated loop".into()))?;
                pc += 1;
                let end_pc = find_matching_end(code, pc)?;
                ctrl.push(ControlFrame {
                    kind: ControlKind::Loop,
                    start_pc: pc,
                    end_pc,
                });
            }
            0x0b => {
                // end
                if ctrl.pop().is_none() {
                    break;
                }
            }
            0x0c | 0x0d => {
                // br / br_if
                let depth = read_leb_u32(code, &mut pc)? as usize;
                let take_branch = if op == 0x0d { pop(&mut stack)? != 0 } else { true };
                if take_branch {
                    if depth >= ctrl.len() {
                        break;
                    }
                    let target_idx = ctrl.len() - 1 - depth;
                    let frame = ctrl[target_idx];
                    match frame.kind {
                        ControlKind::Loop => {
                            ctrl.truncate(target_idx + 1);
                            pc = frame.start_pc;
                        }
                        ControlKind::Block => {
                            ctrl.truncate(target_idx);
                            pc = frame.end_pc;
                        }
                    }
                }
            }
            0x20 => {
                let idx = read_leb_u32(code, &mut pc)? as usize;
                let v = *locals
                    .get(idx)
                    .ok_or_else(|| WasmHostError::ExecutionFailed("local.get out of bounds".into()))?;
                stack.push(v);
            }
            0x21 => {
                let idx = read_leb_u32(code, &mut pc)? as usize;
                let v = pop(&mut stack)?;
                let slot = locals
                    .get_mut(idx)
                    .ok_or_else(|| WasmHostError::ExecutionFailed("local.set out of bounds".into()))?;
                *slot = v;
            }
            0x22 => {
                let idx = read_leb_u32(code, &mut pc)? as usize;
                let v = *stack
                    .last()
                    .ok_or_else(|| WasmHostError::ExecutionFailed("local.tee empty stack".into()))?;
                let slot = locals
                    .get_mut(idx)
                    .ok_or_else(|| WasmHostError::ExecutionFailed("local.tee out of bounds".into()))?;
                *slot = v;
            }
            0x2d => {
                // i32.load8_u
                let _align = read_leb_u32(code, &mut pc)?;
                let offset = read_leb_u32(code, &mut pc)? as usize;
                let base = pop(&mut stack)? as u32 as usize;
                let addr = base
                    .checked_add(offset)
                    .ok_or_else(|| WasmHostError::ExecutionFailed("memory address overflow".into()))?;
                let byte = *memory
                    .get(addr)
                    .ok_or_else(|| WasmHostError::ExecutionFailed("linear memory OOB load".into()))?;
                stack.push(byte as i32);
            }
            0x3a => {
                // i32.store8
                let _align = read_leb_u32(code, &mut pc)?;
                let offset = read_leb_u32(code, &mut pc)? as usize;
                let val = pop(&mut stack)? as u8;
                let base = pop(&mut stack)? as u32 as usize;
                let addr = base
                    .checked_add(offset)
                    .ok_or_else(|| WasmHostError::ExecutionFailed("memory address overflow".into()))?;
                let slot = memory
                    .get_mut(addr)
                    .ok_or_else(|| WasmHostError::ExecutionFailed("linear memory OOB store".into()))?;
                *slot = val;
            }
            0x41 => {
                let val = read_leb_i32(code, &mut pc)?;
                stack.push(val);
            }
            0x45 => {
                let a = pop(&mut stack)?;
                stack.push(i32::from(a == 0));
            }
            0x46 => {
                let b = pop(&mut stack)?;
                let a = pop(&mut stack)?;
                stack.push(i32::from(a == b));
            }
            0x47 => {
                let b = pop(&mut stack)?;
                let a = pop(&mut stack)?;
                stack.push(i32::from(a != b));
            }
            0x49 => {
                let b = pop(&mut stack)? as u32;
                let a = pop(&mut stack)? as u32;
                stack.push(i32::from(a < b));
            }
            0x4d => {
                let b = pop(&mut stack)? as u32;
                let a = pop(&mut stack)? as u32;
                stack.push(i32::from(a >= b));
            }
            0x6a => {
                let b = pop(&mut stack)?;
                let a = pop(&mut stack)?;
                stack.push(a.wrapping_add(b));
            }
            0x6b => {
                let b = pop(&mut stack)?;
                let a = pop(&mut stack)?;
                stack.push(a.wrapping_sub(b));
            }
            0x6c => {
                let b = pop(&mut stack)?;
                let a = pop(&mut stack)?;
                stack.push(a.wrapping_mul(b));
            }
            0x71 => {
                let b = pop(&mut stack)?;
                let a = pop(&mut stack)?;
                stack.push(a & b);
            }
            0x72 => {
                let b = pop(&mut stack)?;
                let a = pop(&mut stack)?;
                stack.push(a | b);
            }
            0x73 => {
                let b = pop(&mut stack)?;
                let a = pop(&mut stack)?;
                stack.push(a ^ b);
            }
            0x74 => {
                let b = pop(&mut stack)?;
                let a = pop(&mut stack)?;
                stack.push(a.wrapping_shl(b as u32));
            }
            0x76 => {
                let b = pop(&mut stack)?;
                let a = pop(&mut stack)? as u32;
                stack.push(a.wrapping_shr(b as u32) as i32);
            }
            other => {
                return Err(WasmHostError::ExecutionFailed(format!(
                    "unsupported WASM opcode 0x{other:02x}"
                )));
            }
        }
    }

    stack
        .pop()
        .ok_or_else(|| WasmHostError::ExecutionFailed("WASM function returned empty stack".into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Real compiled WebAssembly binary exporting `(func (export "add_scaled") (param i32 i32) (result i32) (i32.mul (i32.add (local.get 0) (local.get 1)) (i32.const 10)))`.
    const ADD_SCALED_WASM: &[u8] = &[
        0x00, b'a', b's', b'm', 0x01, 0x00, 0x00, 0x00, // magic + version 1
        // Type section (id=1): 1 func type (i32, i32) -> i32
        0x01, 0x07, 0x01, 0x60, 0x02, 0x7f, 0x7f, 0x01, 0x7f,
        // Function section (id=3): 1 func of type 0
        0x03, 0x02, 0x01, 0x00,
        // Export section (id=7): export "add_scaled" -> func 0
        0x07, 0x0e, 0x01, 0x0a, b'a', b'd', b'd', b'_', b's', b'c', b'a', b'l', b'e', b'd', 0x00, 0x00,
        // Code section (id=10): local.get 0, local.get 1, i32.add, i32.const 10, i32.mul, end
        0x0a, 0x0c, 0x01, 0x0a, 0x00, 0x20, 0x00, 0x20, 0x01, 0x6a, 0x41, 0x0a, 0x6c, 0x0b,
    ];

    #[test]
    fn validates_wasm_magic_and_enforces_sandbox_capabilities() {
        let path = std::env::temp_dir().join(format!("nexa-test-{}.wasm", std::process::id()));
        fs::write(&path, ADD_SCALED_WASM).unwrap();

        let policy = WasmSandboxPolicy::default();
        let desc =
            validate_wasm_component("acme.calc", &path, &[Capability::DockPanelMount], &policy)
                .unwrap();
        assert_eq!(desc.size_bytes, ADD_SCALED_WASM.len());

        // Execute real WASM bytecode through PureRustWasmExecutor!
        let exec = PureRustWasmExecutor::new(policy.clone());
        let out = exec
            .invoke(&desc, "add_scaled", &json!({"args": [17, 25]}))
            .unwrap();
        assert_eq!(out["result"], json!(420));

        // Fuel limit halts execution deterministically.
        let tiny_fuel = WasmSandboxPolicy {
            max_fuel_per_call: 2,
            ..WasmSandboxPolicy::default()
        };
        let limited = PureRustWasmExecutor::new(tiny_fuel);
        let fuel_err = limited
            .invoke(&desc, "add_scaled", &json!({"args": [1, 2]}))
            .unwrap_err();
        assert!(matches!(fuel_err, WasmHostError::FuelExhausted(2)));

        // Disallowed capability is rejected.
        let err = validate_wasm_component("acme.net", &path, &[Capability::WebViewEmbed], &policy)
            .unwrap_err();
        assert!(matches!(err, WasmHostError::CapabilityDenied(Capability::WebViewEmbed)));

        let _ = fs::remove_file(&path);
    }

    #[test]
    fn malformed_oob_and_excessive_locals_wasm_fail_cleanly_without_panic() {
        let exec = PureRustWasmExecutor::new(WasmSandboxPolicy::default());

        // Export section claiming a 50-byte name inside a 3-byte section.
        let oob_export = [
            0x00, b'a', b's', b'm', 0x01, 0x00, 0x00, 0x00, // header
            0x07, 0x03, 0x01, 0x32, b'a', // export section: count=1, name_len=50, only 1 byte left
        ];
        assert!(matches!(
            exec.call_i32_export(&oob_export, "a", &[]),
            Err(WasmHostError::ExecutionFailed(_))
        ));

        // Code section claiming body_len=99 inside a 3-byte section.
        let oob_code = [
            0x00, b'a', b's', b'm', 0x01, 0x00, 0x00, 0x00, // header
            0x0a, 0x03, 0x01, 0x63, 0x00, // code section: count=1, body_len=99, only 1 byte left
        ];
        assert!(matches!(
            exec.call_i32_export(&oob_code, "f", &[]),
            Err(WasmHostError::ExecutionFailed(_))
        ));

        // Code section declaring 20_000 extra locals (> 10_000 cap).
        // 20_000 in unsigned LEB128 = 0xa0, 0x9c, 0x01
        let excessive_locals = [
            0x00, b'a', b's', b'm', 0x01, 0x00, 0x00, 0x00, // header
            0x0a, 0x08, 0x01, 0x06, 0x01, 0xa0, 0x9c, 0x01, 0x7f, 0x0b,
        ];
        assert!(matches!(
            exec.call_i32_export(&excessive_locals, "f", &[]),
            Err(WasmHostError::ExecutionFailed(_))
        ));
    }
}
