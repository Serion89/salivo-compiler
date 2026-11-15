// SPDX-License-Identifier: FSL-1.1-Apache-2.0
use crate::lexer::token::{Token, TokenKind};
use salivo_common::error::{LexError, LexErrorKind};
use salivo_common::span::Span;

/// The Salivo Lexer.
/// Produces a stream of tokens from a source string.
/// It uses a zero-allocation design, meaning it yields string slices
/// pointing directly to the input source instead of allocating new Strings.
pub struct Lexer<'a> {
    source: &'a str,
    bytes: &'a [u8],
    pos: usize,
    line: usize,
    column: usize,
}

impl<'a> Lexer<'a> {
    pub fn new(source: &'a str) -> Self {
        Self {
            source,
            bytes: source.as_bytes(),
            pos: 0,
            line: 1,
            column: 1,
        }
    }

    /// Lexes the entire source string into a vector of tokens.
    pub fn lex(mut self) -> Result<Vec<Token<'a>>, LexError> {
        let mut tokens = Vec::new();
        loop {
            self.skip_whitespace_and_comments()?;
            if self.is_at_end() {
                tokens.push(Token::new(TokenKind::Eof, self.current_span(0), ""));
                break;
            }
            let token = self.next_token()?;
            tokens.push(token);
        }
        Ok(tokens)
    }

    fn next_token(&mut self) -> Result<Token<'a>, LexError> {
        let start_pos = self.pos;
        let start_line = self.line;
        let start_column = self.column;
        let c = self.advance();

        let kind = match c {
            // Delimiters
            b'(' => TokenKind::LParen,
            b')' => TokenKind::RParen,
            b'{' => TokenKind::LBrace,
            b'}' => TokenKind::RBrace,
            b'[' => TokenKind::LBracket,
            b']' => TokenKind::RBracket,
            b',' => TokenKind::Comma,
            b';' => TokenKind::Semicolon,
            b':' => {
                if self.match_byte(b':') {
                    TokenKind::ColonColon
                } else {
                    TokenKind::Colon
                }
            }
            b'?' => TokenKind::Question,

            // Single/Double character operators
            b'+' => {
                if self.match_byte(b'=') {
                    TokenKind::PlusEqual
                } else if self.match_byte(b'+') {
                    TokenKind::PlusPlus
                } else {
                    TokenKind::Plus
                }
            }
            b'-' => {
                if self.match_byte(b'=') {
                    TokenKind::MinusEqual
                } else if self.match_byte(b'-') {
                    TokenKind::MinusMinus
                } else if self.match_byte(b'>') {
                    TokenKind::Arrow
                } else {
                    TokenKind::Minus
                }
            }
            b'*' => {
                if self.match_byte(b'=') {
                    TokenKind::StarEqual
                } else {
                    TokenKind::Star
                }
            }
            b'/' => {
                if self.match_byte(b'=') {
                    TokenKind::SlashEqual
                } else {
                    TokenKind::Slash
                }
            }
            b'%' => {
                if self.match_byte(b'=') {
                    TokenKind::PercentEqual
                } else {
                    TokenKind::Percent
                }
            }
            b'=' => {
                if self.match_byte(b'=') {
                    TokenKind::EqualEqual
                } else if self.match_byte(b'>') {
                    TokenKind::FatArrow
                } else {
                    TokenKind::Equal
                }
            }
            b'!' => {
                if self.match_byte(b'=') {
                    TokenKind::BangEqual
                } else {
                    TokenKind::Bang
                }
            }
            b'>' => {
                // Check for HeaderImport
                if self.match_byte(b'<') {
                    TokenKind::HeaderImport
                } else if self.match_byte(b'=') {
                    TokenKind::GreaterEqual
                } else if self.match_byte(b'>') {
                    TokenKind::Shr
                } else {
                    TokenKind::Greater
                }
            }
            b'<' => {
                if self.match_byte(b'=') {
                    TokenKind::LessEqual
                } else if self.match_byte(b'<') {
                    TokenKind::Shl
                } else {
                    TokenKind::Less
                }
            }
            b'&' => {
                if self.match_byte(b'&') {
                    TokenKind::AndAnd
                } else {
                    TokenKind::Ampersand
                }
            }
            b'|' => {
                if self.match_byte(b'|') {
                    TokenKind::OrOr
                } else {
                    TokenKind::Pipe
                }
            }
            b'^' => TokenKind::Caret,
            b'~' => TokenKind::Tilde,

            b'_' => {
                if !self.is_at_end() && (self.peek().is_ascii_alphanumeric() || self.peek() == b'_')
                {
                    return self.identifier_or_keyword(start_pos, start_line, start_column);
                } else {
                    TokenKind::Underscore
                }
            }
            b'.' => {
                let mut next_idx = start_pos + 1;
                if next_idx < self.source.len() && self.source.as_bytes()[next_idx] == b'.' {
                    next_idx += 1;
                    if next_idx < self.source.len() && self.source.as_bytes()[next_idx] == b'=' {
                        self.pos = next_idx + 1;
                        self.column = start_column + 3;
                        TokenKind::DotDotEqual
                    } else {
                        self.pos = next_idx;
                        self.column = start_column + 2;
                        TokenKind::DotDot
                    }
                } else {
                    TokenKind::Dot
                }
            }

            // Strings, Chars, Numbers, Identifiers
            b'$' => {
                if !self.is_at_end() && self.peek() == b'"' {
                    self.advance(); // consume '"'
                    return self.string_literal(start_pos, start_line, start_column);
                } else {
                    TokenKind::Dollar
                }
            }
            b'"' => return self.string_literal(start_pos, start_line, start_column),
            b'\'' => return self.char_literal(start_pos, start_line, start_column),

            _ if c.is_ascii_digit() => {
                return self.number_literal(start_pos, start_line, start_column)
            }
            _ if c.is_ascii_alphabetic() || c == b'_' => {
                return self.identifier_or_keyword(start_pos, start_line, start_column)
            }

            _ => {
                // If it's a non-ascii character that is alphabetic, we handle it
                let ch = self.source[start_pos..].chars().next().unwrap();
                if ch.is_alphabetic() {
                    // Wind back and parse as identifier
                    self.pos = start_pos;
                    self.column = start_column;
                    return self.identifier_or_keyword(start_pos, start_line, start_column);
                }
                return Err(LexError::new(
                    LexErrorKind::InvalidCharacter(ch),
                    self.current_span(ch.len_utf8()),
                ));
            }
        };

        let span = Span::new(start_pos, self.pos, start_line, start_column);
        let lexeme = &self.source[start_pos..self.pos];
        Ok(Token::new(kind, span, lexeme))
    }

    fn string_literal(
        &mut self,
        start_pos: usize,
        start_line: usize,
        start_column: usize,
    ) -> Result<Token<'a>, LexError> {
        while !self.is_at_end() && self.peek() != b'"' {
            if self.peek() == b'\n' {
                self.line += 1;
                self.column = 1;
            }
            if self.peek() == b'\\' {
                self.advance(); // consume '\'
                if !self.is_at_end() {
                    self.advance(); // consume escaped char
                }
            } else {
                self.advance_char();
            }
        }

        if self.is_at_end() {
            let span = Span::new(start_pos, self.pos, start_line, start_column);
            return Err(LexError::new(LexErrorKind::UnterminatedString, span));
        }

        self.advance(); // consume closing quote
        let span = Span::new(start_pos, self.pos, start_line, start_column);
        let lexeme = &self.source[start_pos..self.pos];
        Ok(Token::new(TokenKind::StringLiteral, span, lexeme))
    }

    fn char_literal(
        &mut self,
        start_pos: usize,
        start_line: usize,
        start_column: usize,
    ) -> Result<Token<'a>, LexError> {
        if self.is_at_end() {
            let span = Span::new(start_pos, self.pos, start_line, start_column);
            return Err(LexError::new(LexErrorKind::UnterminatedString, span));
        }

        let c = self.peek();
        if c == b'\\' {
            self.advance(); // consume '\'
            if !self.is_at_end() {
                self.advance(); // consume escaped char
            }
        } else {
            self.advance_char();
        }

        if self.is_at_end() || self.peek() != b'\'' {
            let span = Span::new(start_pos, self.pos, start_line, start_column);
            return Err(LexError::new(LexErrorKind::UnterminatedString, span));
        }

        self.advance(); // consume closing quote
        let span = Span::new(start_pos, self.pos, start_line, start_column);
        let lexeme = &self.source[start_pos..self.pos];
        Ok(Token::new(TokenKind::Character, span, lexeme))
    }

    fn number_literal(
        &mut self,
        start_pos: usize,
        start_line: usize,
        start_column: usize,
    ) -> Result<Token<'a>, LexError> {
        let mut is_float = false;

        if self.bytes[start_pos] == b'0'
            && !self.is_at_end()
            && (self.peek() == b'x' || self.peek() == b'X')
        {
            self.advance(); // consume 'x' or 'X'
            while !self.is_at_end() && (self.peek().is_ascii_hexdigit() || self.peek() == b'_') {
                self.advance();
            }
        } else if self.bytes[start_pos] == b'0'
            && !self.is_at_end()
            && (self.peek() == b'b' || self.peek() == b'B')
        {
            self.advance(); // consume 'b' or 'B'
            while !self.is_at_end()
                && (self.peek() == b'0' || self.peek() == b'1' || self.peek() == b'_')
            {
                self.advance();
            }
        } else if self.bytes[start_pos] == b'0'
            && !self.is_at_end()
            && (self.peek() == b'o' || self.peek() == b'O')
        {
            self.advance(); // consume 'o' or 'O'
            while !self.is_at_end()
                && ((self.peek() >= b'0' && self.peek() <= b'7') || self.peek() == b'_')
            {
                self.advance();
            }
        } else {
            while !self.is_at_end() && (self.peek().is_ascii_digit() || self.peek() == b'_') {
                self.advance();
            }

            if !self.is_at_end() && self.peek() == b'.' {
                // Might be a float, check next (must not be `..`)
                if self.pos + 1 < self.bytes.len() && self.bytes[self.pos + 1].is_ascii_digit() {
                    is_float = true;
                    self.advance(); // consume '.'
                    while !self.is_at_end() && (self.peek().is_ascii_digit() || self.peek() == b'_')
                    {
                        self.advance();
                    }
                }
            }

            // Check for scientific exponent 'e' or 'E'
            if !self.is_at_end() && (self.peek() == b'e' || self.peek() == b'E') {
                let mut offset = self.pos + 1;
                let has_sign = if offset < self.bytes.len()
                    && (self.bytes[offset] == b'+' || self.bytes[offset] == b'-')
                {
                    offset += 1;
                    true
                } else {
                    false
                };
                if offset < self.bytes.len() && self.bytes[offset].is_ascii_digit() {
                    is_float = true;
                    self.advance(); // consume 'e' or 'E'
                    if has_sign {
                        self.advance(); // consume '+' or '-'
                    }
                    while !self.is_at_end() && (self.peek().is_ascii_digit() || self.peek() == b'_')
                    {
                        self.advance();
                    }
                }
            }
        }

        let kind = if is_float {
            TokenKind::FloatLiteral
        } else {
            TokenKind::Integer
        };

        let span = Span::new(start_pos, self.pos, start_line, start_column);
        let lexeme = &self.source[start_pos..self.pos];
        Ok(Token::new(kind, span, lexeme))
    }

    fn identifier_or_keyword(
        &mut self,
        start_pos: usize,
        start_line: usize,
        start_column: usize,
    ) -> Result<Token<'a>, LexError> {
        while !self.is_at_end() {
            let c = self.peek();
            if c.is_ascii_alphanumeric() || c == b'_' {
                self.advance();
            } else if c >= 128 {
                // Handle unicode alphabetic characters in identifiers
                let ch = self.source[self.pos..].chars().next().unwrap();
                if ch.is_alphabetic() || ch.is_numeric() {
                    self.pos += ch.len_utf8();
                    self.column += 1;
                } else {
                    break;
                }
            } else {
                break;
            }
        }

        let lexeme = &self.source[start_pos..self.pos];
        let kind = TokenKind::lookup_keyword(lexeme).unwrap_or(TokenKind::Identifier);

        // Wait, HeaderImport `><salivo.std.io` starts with `><` which is TokenKind::HeaderImport.
        // Wait, the specification says: `><salivo.std.io` should be properly tokenized.
        // My implementation parses `><` as HeaderImport. Then `salivo.std.io` will be Identifier, Dot, Identifier, Dot, Identifier.
        // If the user wants the entire header import to be a single token, wait, no, they said "Support Salivo's official header syntax... The lexer should tokenize this correctly... Do NOT replace it with import". So a `><` followed by identifiers and dots is perfect.

        let span = Span::new(start_pos, self.pos, start_line, start_column);
        Ok(Token::new(kind, span, lexeme))
    }

    fn skip_whitespace_and_comments(&mut self) -> Result<(), LexError> {
        loop {
            if self.is_at_end() {
                break;
            }
            let c = self.peek();
            match c {
                b' ' | b'\r' | b'\t' => {
                    self.advance();
                }
                // U+FEFF, a UTF-8 byte order mark (Windows editors, PowerShell 5 `Set-Content -Encoding
                // utf8`): whitespace, also where sf joins a BOM file into a larger source
                0xEF if self.bytes[self.pos..].starts_with(&[0xEF, 0xBB, 0xBF]) => {
                    self.pos += 3;
                }
                b'\n' => {
                    self.line += 1;
                    self.column = 1;
                    self.pos += 1;
                }
                b'/' => {
                    if self.pos + 1 < self.bytes.len() {
                        let next = self.bytes[self.pos + 1];
                        if next == b'/' {
                            // Single line comment
                            while !self.is_at_end() && self.peek() != b'\n' {
                                self.advance_char();
                            }
                        } else if next == b'*' {
                            // Multi-line comment
                            let start_line = self.line;
                            let start_col = self.column;
                            let start_pos = self.pos;

                            self.advance(); // consume '/'
                            self.advance(); // consume '*'
                            let mut terminated = false;

                            while !self.is_at_end() {
                                if self.peek() == b'\n' {
                                    self.line += 1;
                                    self.column = 1;
                                    self.pos += 1;
                                } else if self.peek() == b'*'
                                    && self.pos + 1 < self.bytes.len()
                                    && self.bytes[self.pos + 1] == b'/'
                                {
                                    self.advance(); // '*'
                                    self.advance(); // '/'
                                    terminated = true;
                                    break;
                                } else {
                                    self.advance_char();
                                }
                            }

                            if !terminated {
                                return Err(LexError::new(
                                    LexErrorKind::UnterminatedComment,
                                    Span::new(start_pos, self.pos, start_line, start_col),
                                ));
                            }
                        } else {
                            break;
                        }
                    } else {
                        break;
                    }
                }
                _ => break,
            }
        }
        Ok(())
    }

    fn advance(&mut self) -> u8 {
        let c = self.bytes[self.pos];
        self.pos += 1;
        self.column += 1;
        c
    }

    fn advance_char(&mut self) -> char {
        let ch = self.source[self.pos..].chars().next().unwrap();
        self.pos += ch.len_utf8();
        self.column += 1;
        ch
    }

    fn match_byte(&mut self, expected: u8) -> bool {
        if self.is_at_end() {
            return false;
        }
        if self.bytes[self.pos] != expected {
            return false;
        }
        self.pos += 1;
        self.column += 1;
        true
    }

    fn peek(&self) -> u8 {
        self.bytes[self.pos]
    }

    fn is_at_end(&self) -> bool {
        self.pos >= self.bytes.len()
    }

    fn current_span(&self, len: usize) -> Span {
        Span::new(
            self.pos.saturating_sub(len),
            self.pos,
            self.line,
            self.column.saturating_sub(len),
        )
    }
}
