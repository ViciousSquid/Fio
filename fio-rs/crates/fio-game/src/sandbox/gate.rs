//! What is checked of a module before the interpreter sees it: that it is
//! valid (by a second validator, newer than the interpreter's own), that it
//! asks for nothing but Fio's calls, and that no part of it is so large that
//! compiling it could take long.

use super::{calls, limits};
use wasmparser::{
    ElementItems, ExternalKind, FuncValidatorAllocations, Parser, Payload, TypeRef, ValidPayload,
    Validator, WasmFeatures,
};

const EXPORTS: [&str; 10] = [
    "fio_api",
    "fio_alloc",
    "fio_start",
    "fio_tick",
    "fio_event",
    "fio_before_hit",
    "fio_save",
    "fio_load",
    "fio_help",
    "fio_helped",
];

fn features() -> WasmFeatures {
    WasmFeatures::MUTABLE_GLOBAL
        | WasmFeatures::SATURATING_FLOAT_TO_INT
        | WasmFeatures::SIGN_EXTENSION
        | WasmFeatures::BULK_MEMORY
        | WasmFeatures::BULK_MEMORY_OPT
        | WasmFeatures::CALL_INDIRECT_OVERLONG
        | WasmFeatures::FLOATS
}

/// A name out of a module, for a message: short, and nothing but text.
fn shown(name: &str) -> String {
    name.chars().take(60).flat_map(char::escape_debug).collect()
}

fn at_most(what: &str, count: impl Into<u64>, most: impl Into<u64>) -> Result<(), String> {
    let (count, most) = (count.into(), most.into());
    if count > most {
        return Err(format!(
            "the code has too many {what}: {count}, and {most} is the most"
        ));
    }
    Ok(())
}

pub fn check(wasm: &[u8]) -> Result<(), String> {
    if wasm.len() > limits::MODULE_BYTES {
        return Err(format!(
            "the code is too large: {} bytes, and {} is the most",
            wasm.len(),
            limits::MODULE_BYTES
        ));
    }
    let invalid = |e: wasmparser::BinaryReaderError| {
        format!("the code is not a valid WebAssembly module: {e}")
    };
    let mut validator = Validator::new_with_features(features());
    let mut spare = FuncValidatorAllocations::default();
    let mut items = 0u64;
    let mut variables = 0u64;
    for payload in Parser::new(0).parse_all(wasm) {
        let payload = payload.map_err(invalid)?;
        // The lists' lengths before what is in them.
        match &payload {
            Payload::TypeSection(types) => at_most("types", types.count(), limits::TYPES)?,
            Payload::ImportSection(imports) => {
                at_most("imports", imports.count(), limits::IMPORTS)?;
                for import in imports.clone().into_imports() {
                    let import = import.map_err(invalid)?;
                    let named = format!("`{}.{}`", shown(import.module), shown(import.name));
                    if import.module != calls::MODULE || !calls::NAMES.contains(&import.name) {
                        return Err(format!(
                            "the code asks for {named}, which Fio does not give"
                        ));
                    }
                    if !matches!(import.ty, TypeRef::Func(_)) {
                        return Err(format!(
                            "the code asks for {named} as something other than a function"
                        ));
                    }
                }
            }
            Payload::FunctionSection(functions) => {
                at_most("functions", functions.count(), limits::FUNCTIONS)?
            }
            Payload::TableSection(tables) => {
                for table in tables.clone() {
                    at_most(
                        "table items",
                        table.map_err(invalid)?.ty.initial,
                        limits::TABLE_ITEMS as u64,
                    )?;
                }
            }
            Payload::MemorySection(memories) => {
                for memory in memories.clone() {
                    let pages = (limits::MEMORY_BYTES >> 16) as u64;
                    at_most(
                        "pages of memory (64 KB)",
                        memory.map_err(invalid)?.initial,
                        pages,
                    )?;
                }
            }
            Payload::GlobalSection(globals) => {
                at_most("globals", globals.count(), limits::GLOBALS)?
            }
            Payload::ExportSection(exports) => {
                at_most("exports", exports.count(), limits::EXPORTS)?;
                for export in exports.clone() {
                    let export = export.map_err(invalid)?;
                    if !export.name.starts_with("fio_") {
                        continue;
                    }
                    let named = shown(export.name);
                    if !EXPORTS.contains(&export.name) {
                        return Err(format!(
                            "the code exports `{named}`, which Fio does not know"
                        ));
                    }
                    if export.kind != ExternalKind::Func {
                        return Err(format!(
                            "the code's `{named}` is not a function of the right type"
                        ));
                    }
                }
            }
            Payload::StartSection { .. } => {
                return Err(
                    "the code has a start section; Fio calls `fio_start` instead".to_owned(),
                );
            }
            Payload::ElementSection(elements) => {
                at_most("element segments", elements.count(), limits::SEGMENTS)?;
                for element in elements.clone() {
                    items += match element.map_err(invalid)?.items {
                        ElementItems::Functions(list) => u64::from(list.count()),
                        ElementItems::Expressions(_, list) => u64::from(list.count()),
                    };
                }
                at_most("table items", items, limits::TABLE_ITEMS as u64)?;
            }
            Payload::DataCountSection { count, .. } => {
                at_most("data segments", *count, limits::SEGMENTS)?
            }
            Payload::DataSection(data) => at_most("data segments", data.count(), limits::SEGMENTS)?,
            Payload::CodeSectionStart { size, .. } => {
                at_most("bytes of functions", *size, limits::CODE_BYTES as u64)?;
            }
            _ => {}
        }
        match validator.payload(&payload).map_err(invalid)? {
            ValidPayload::Ok => {}
            ValidPayload::Parser(_) => {
                return Err("the code is not a plain WebAssembly module".to_owned())
            }
            ValidPayload::Func(function, body) => {
                let mut function = function.into_validator(spare);
                let mut reader = body.get_binary_reader();
                function.read_locals(&mut reader).map_err(invalid)?;
                reader.set_features(features());
                at_most(
                    "variables in one function",
                    function.len_locals(),
                    limits::LOCALS,
                )?;
                variables += u64::from(function.len_locals());
                at_most(
                    "variables in all its functions",
                    variables,
                    limits::ALL_LOCALS,
                )?;
                while !reader.eof() {
                    let at = reader.original_position();
                    reader
                        .visit_operator(&mut function.visitor(at))
                        .map_err(invalid)?
                        .map_err(invalid)?;
                    at_most(
                        "blocks inside each other",
                        function.control_stack_height(),
                        limits::BLOCK_DEPTH,
                    )?;
                    at_most(
                        "values at once in one function",
                        function.operand_stack_height(),
                        limits::VALUES,
                    )?;
                }
                reader
                    .finish_expression(&function.visitor(reader.original_position()))
                    .map_err(invalid)?;
                spare = function.into_allocations();
            }
            ValidPayload::End(types) => {
                for i in 0..types.as_ref().core_type_count_in_module() {
                    let id = types.as_ref().core_type_at_in_module(i);
                    let parameters = types[id].unwrap_func().params().len();
                    at_most(
                        "parameters of one function",
                        parameters as u64,
                        limits::PARAMETERS as u64,
                    )?;
                }
            }
        }
    }
    Ok(())
}
