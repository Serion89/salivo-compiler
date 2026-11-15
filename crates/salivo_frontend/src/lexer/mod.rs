// SPDX-License-Identifier: FSL-1.1-ALv2
pub mod core;
#[cfg(test)]
pub mod tests;
pub mod token;

pub use core::Lexer;
pub use token::{Token, TokenKind};
