// SPDX-License-Identifier: FSL-1.1-Apache-2.0
#[cfg(test)]
mod tests {
    use crate::lexer::core::Lexer;
    use crate::lexer::token::{Token, TokenKind};

    fn lex(source: &str) -> Vec<Token<'_>> {
        let lexer = Lexer::new(source);
        lexer.lex().expect("Failed to lex source")
    }

    #[test]
    fn test_keywords() {
        let tokens = lex(
            "func let const int long short byte float double bool char string struct enum if else while for return true false break continue"
        );
        let expected = vec![
            TokenKind::Func,
            TokenKind::Let,
            TokenKind::Const,
            TokenKind::Int,
            TokenKind::Long,
            TokenKind::Short,
            TokenKind::Byte,
            TokenKind::Float,
            TokenKind::Double,
            TokenKind::Bool,
            TokenKind::CharKeyword,
            TokenKind::StringKeyword,
            TokenKind::Struct,
            TokenKind::Enum,
            TokenKind::If,
            TokenKind::Else,
            TokenKind::While,
            TokenKind::For,
            TokenKind::Return,
            TokenKind::True,
            TokenKind::False,
            TokenKind::Break,
            TokenKind::Continue,
            TokenKind::Eof,
        ];

        for (i, token) in tokens.iter().enumerate() {
            assert_eq!(token.kind, expected[i]);
        }
    }

    #[test]
    fn test_header_import() {
        let tokens = lex("><salivo.std.io");
        assert_eq!(tokens[0].kind, TokenKind::HeaderImport);
        assert_eq!(tokens[1].kind, TokenKind::Identifier);
        assert_eq!(tokens[1].lexeme, "salivo");
        assert_eq!(tokens[2].kind, TokenKind::Dot);
        assert_eq!(tokens[3].kind, TokenKind::Identifier);
        assert_eq!(tokens[3].lexeme, "std");
        assert_eq!(tokens[4].kind, TokenKind::Dot);
        assert_eq!(tokens[5].kind, TokenKind::Identifier);
        assert_eq!(tokens[5].lexeme, "io");
    }

    #[test]
    fn test_identifiers() {
        let tokens = lex("player main outln myVariable Player123 network_socket");
        let expected_lexemes = [
            "player",
            "main",
            "outln",
            "myVariable",
            "Player123",
            "network_socket",
        ];

        for (i, lexeme) in expected_lexemes.iter().enumerate() {
            assert_eq!(tokens[i].kind, TokenKind::Identifier);
            assert_eq!(tokens[i].lexeme, *lexeme);
        }
    }

    #[test]
    fn test_literals() {
        let tokens = lex("10 3.14 'A' \"Hello\"");
        assert_eq!(tokens[0].kind, TokenKind::Integer);
        assert_eq!(tokens[0].lexeme, "10");
        assert_eq!(tokens[1].kind, TokenKind::FloatLiteral);
        assert_eq!(tokens[1].lexeme, "3.14");
        assert_eq!(tokens[2].kind, TokenKind::Character);
        assert_eq!(tokens[2].lexeme, "'A'");
        assert_eq!(tokens[3].kind, TokenKind::StringLiteral);
        assert_eq!(tokens[3].lexeme, "\"Hello\"");
    }

    #[test]
    fn test_operators_and_delimiters() {
        let tokens =
            lex("+ - * / % = == != > < >= <= && || ! += -= *= /= ++ -- -> . : ? ( ) { } [ ] , ;");
        let expected = vec![
            TokenKind::Plus,
            TokenKind::Minus,
            TokenKind::Star,
            TokenKind::Slash,
            TokenKind::Percent,
            TokenKind::Equal,
            TokenKind::EqualEqual,
            TokenKind::BangEqual,
            TokenKind::Greater,
            TokenKind::Less,
            TokenKind::GreaterEqual,
            TokenKind::LessEqual,
            TokenKind::AndAnd,
            TokenKind::OrOr,
            TokenKind::Bang,
            TokenKind::PlusEqual,
            TokenKind::MinusEqual,
            TokenKind::StarEqual,
            TokenKind::SlashEqual,
            TokenKind::PlusPlus,
            TokenKind::MinusMinus,
            TokenKind::Arrow,
            TokenKind::Dot,
            TokenKind::Colon,
            TokenKind::Question,
            TokenKind::LParen,
            TokenKind::RParen,
            TokenKind::LBrace,
            TokenKind::RBrace,
            TokenKind::LBracket,
            TokenKind::RBracket,
            TokenKind::Comma,
            TokenKind::Semicolon,
            TokenKind::Eof,
        ];

        for (i, token) in tokens.iter().enumerate() {
            assert_eq!(token.kind, expected[i], "Mismatch at index {}", i);
        }
    }

    #[test]
    fn test_comments_and_whitespace() {
        let source = "
            // this is a single line comment
            int x = 10;
            /* this is a 
               multi-line comment */
            float y = 20.0;
        ";
        let tokens = lex(source);
        // int x = 10; float y = 20.0; EOF
        assert_eq!(tokens.len(), 11);
        assert_eq!(tokens[0].kind, TokenKind::Int);
        assert_eq!(tokens[1].lexeme, "x");
        assert_eq!(tokens[2].kind, TokenKind::Equal);
        assert_eq!(tokens[3].kind, TokenKind::Integer);
        assert_eq!(tokens[4].kind, TokenKind::Semicolon);

        assert_eq!(tokens[5].kind, TokenKind::Float);
        assert_eq!(tokens[6].lexeme, "y");
        assert_eq!(tokens[7].kind, TokenKind::Equal);
        assert_eq!(tokens[8].kind, TokenKind::FloatLiteral);
        assert_eq!(tokens[9].kind, TokenKind::Semicolon);
    }

    #[test]
    fn test_unterminated_string() {
        let lexer = Lexer::new("\"Unterminated");
        let result = lexer.lex();
        assert!(result.is_err());
    }

    #[test]
    fn test_unterminated_comment() {
        let lexer = Lexer::new("/* Unterminated");
        let result = lexer.lex();
        assert!(result.is_err());
    }
}
