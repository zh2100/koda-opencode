//! The contract's generated Rust types.
//! Generated from crates/opencode-plugin-spec/contract.json by `cargo run -p opencode-plugin-spec -- --write`. Do not edit.

mod data;
mod data_ext;
mod data_extra;
mod enums;
mod enums_ext;
mod manifest;
mod nodes;
mod registry;
mod specs;
mod tokens;

pub use data::*;
pub use data_ext::*;
pub use data_extra::*;
pub use enums::*;
pub use enums_ext::*;
pub use manifest::*;
pub use nodes::*;
pub use registry::*;
pub use specs::*;
pub use tokens::*;
