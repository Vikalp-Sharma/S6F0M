//! S6F0M host tools: parser, compiler, interpreter, converter, and UF2 packer.

pub mod ast;
pub mod compiler;
pub mod converter;
pub mod fogdata;
pub mod lexer;
pub mod mock;
pub mod parser;
pub mod uf2;

pub use compiler::{compile_file, compile_source, Compiled, CompileStats, Diag};
pub use mock::MockBoard;

/// Prebuilt RP2040 VM runtime. Rebuild it with `make runtime`.
pub const RUNTIME_RP2040: &[u8] = include_bytes!("../../../runtime/rp2040_runtime.bin");

/// Build a flashable UF2 from a compiled S6F0M module.
pub fn build_firmware(module: &[u8]) -> Result<Vec<u8>, String> {
    uf2::build_uf2(RUNTIME_RP2040, module)
}
