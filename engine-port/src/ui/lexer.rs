//! Colors JavaScript one character at a time, for scripts typed into the talk box.
//! Port of C++ `lexer.h`.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Token {
    Space,
    Quote,
    Escape,
    Text,
    Number,
    /// Something that cannot be there.
    Error,
    Operator,
    Identifier,
    Keyword,
    Comment,
    Round,
    Square,
    Curly,
    /// `${` and `}` in a template string.
    Template,
}

const KEYWORDS: [&[u8]; 103] = [
    b"break",
    b"case",
    b"catch",
    b"class",
    b"const",
    b"continue",
    b"default",
    b"delete",
    b"do",
    b"else",
    b"enum",
    b"export",
    b"extends",
    b"false",
    b"finally",
    b"for",
    b"function",
    b"if",
    b"implements",
    b"import",
    b"in",
    b"instanceof",
    b"interface",
    b"let",
    b"new",
    b"null",
    b"package",
    b"private",
    b"protected",
    b"public",
    b"return",
    b"super",
    b"switch",
    b"static",
    b"this",
    b"throw",
    b"try",
    b"true",
    b"typeof",
    b"var",
    b"void",
    b"while",
    b"with",
    b"ak",
    b"akPrint",
    b"Object",
    b"Function",
    b"Array",
    b"Number",
    b"Boolean",
    b"String",
    b"Symbol",
    b"Date",
    b"Promise",
    b"RegExp",
    b"ArrayBuffer",
    b"Uint8Array",
    b"Int8Array",
    b"Uint16Array",
    b"Int16Array",
    b"Uint32Array",
    b"Int32Array",
    b"Float32Array",
    b"Float64Array",
    b"Uint8ClampedArray",
    b"BigUint64Array",
    b"BigInt64Array",
    b"DataView",
    b"Map",
    b"BigInt",
    b"Set",
    b"WeakMap",
    b"WeakSet",
    b"Proxy",
    b"Reflect",
    b"FinalizationRegistry",
    b"WeakRef",
    b"Error",
    b"AggregateError",
    b"EvalError",
    b"RangeError",
    b"ReferenceError",
    b"SyntaxError",
    b"TypeError",
    b"URIError",
    b"JSON",
    b"Math",
    b"Intl",
    b"decodeURI",
    b"decodeURIComponent",
    b"encodeURI",
    b"encodeURIComponent",
    b"escape",
    b"unescape",
    b"eval",
    b"isFinite",
    b"isNaN",
    b"parseFloat",
    b"parseInt",
    b"Infinity",
    b"NaN",
    b"undefined",
    b"globalThis",
];

#[derive(Debug, Clone, Copy, Default, PartialEq)]
enum State {
    #[default]
    Pure,
    /// The strings have their quote with them.
    String(u8),
    StringEscape(u8),
    /// Number of digits so far.
    StringOctal(u8, u8),
    /// Number of digits so far, four at the end; `\x` starts with two.
    StringHex(u8, u8),
    StringHexGroup(u8),
    /// `$` in a template string.
    Dollar,
    Slash,
    LineComment,
    BlockComment,
    BlockCommentStar,
    Word,
    Dot,
    Zero,
    /// Digits after a zero, which may be octal or the start of a float.
    Octal,
    Decimal,
    Hex,
    Binary,
    Fraction,
    Exponent,
    SignedExponent,
}

#[derive(Default)]
pub struct Lexer {
    state: State,
    /// Template strings we are in the `${}` of.
    depth: u32,
    word: Vec<u8>,
    /// Characters since the start of a name that may turn out to be called.
    call: usize,
}

impl Lexer {
    /// What the next character is, and how many characters before it get its color too.
    /// For [`Token::Round`] and [`Token::Square`] these are the called or indexed name.
    pub fn next(&mut self, c: u8) -> (Token, usize) {
        use State::*;
        let plain = |token| (token, 0);
        match self.state {
            Pure => self.pure(c),
            String(quote) => {
                self.state = match c {
                    _ if c == quote => return self.end(Token::Quote),
                    b'\n' if quote != b'`' => return self.end(Token::Error),
                    b'\\' => StringEscape(quote),
                    b'$' if quote == b'`' => {
                        self.state = Dollar;
                        return plain(Token::Template);
                    }
                    _ => return plain(Token::Text),
                };
                plain(Token::Escape)
            }
            Dollar if c == b'{' => {
                self.depth += 1;
                self.end(Token::Template)
            }
            Dollar => {
                self.state = String(b'`');
                (Token::Text, 1)
            }
            StringEscape(quote) => {
                self.state = match c {
                    b'\n' if quote != b'`' => return self.end(Token::Error),
                    b'u' => StringHex(quote, 0),
                    b'x' => StringHex(quote, 2),
                    b'0'..=b'3' => StringOctal(quote, 1),
                    _ => String(quote),
                };
                plain(Token::Escape)
            }
            StringOctal(quote, digits) => match c {
                b'0'..=b'7' => {
                    self.state = match digits {
                        2 => String(quote),
                        _ => StringOctal(quote, digits + 1),
                    };
                    plain(Token::Escape)
                }
                _ => self.after_escape(quote, c),
            },
            StringHex(quote, 0) if c == b'{' => {
                self.state = StringHexGroup(quote);
                plain(Token::Escape)
            }
            StringHex(quote, digits) if c.is_ascii_hexdigit() => {
                self.state = match digits {
                    3 => String(quote),
                    _ => StringHex(quote, digits + 1),
                };
                plain(Token::Escape)
            }
            StringHexGroup(quote) if c.is_ascii_hexdigit() || c == b'}' => {
                if c == b'}' {
                    self.state = String(quote);
                }
                plain(Token::Escape)
            }
            StringHexGroup(b'`') if c == b'$' => {
                self.state = Dollar;
                plain(Token::Escape)
            }
            StringHex(quote, _) | StringHexGroup(quote) => self.after_escape(quote, c),
            Slash => {
                self.state = match c {
                    b'*' => BlockComment,
                    b'/' => LineComment,
                    _ => return self.again(c),
                };
                (Token::Comment, 1)
            }
            LineComment => {
                if c == b'\n' {
                    self.state = Pure;
                }
                plain(Token::Comment)
            }
            BlockComment | BlockCommentStar => {
                self.state = match c {
                    b'*' => BlockCommentStar,
                    b'/' if self.state == BlockCommentStar => Pure,
                    _ => BlockComment,
                };
                plain(Token::Comment)
            }
            Word => {
                let was_keyword = KEYWORDS.contains(&&self.word[..]);
                if !(c.is_ascii_alphanumeric() || c == b'_' || c == b'$') {
                    // `while (` is no call.
                    if was_keyword {
                        self.call = 0;
                    }
                    return self.again(c);
                }
                let length = self.word.len();
                self.word.push(c);
                self.call += 1;
                let is_keyword = KEYWORDS.contains(&&self.word[..]);
                let token = match is_keyword {
                    true => Token::Keyword,
                    false => Token::Identifier,
                };
                (token, if is_keyword != was_keyword { length } else { 0 })
            }
            Dot if c.is_ascii_digit() => {
                self.state = Fraction;
                (Token::Number, 1)
            }
            Dot => self.again(c),
            Zero | Octal | Decimal | Hex | Binary | Fraction | Exponent | SignedExponent => {
                self.state = match (self.state, c) {
                    (Hex, _) if c.is_ascii_hexdigit() => Hex,
                    (Binary, b'0' | b'1') => Binary,
                    (Hex | Binary, _) => return self.again(c),
                    (Exponent, b'0'..=b'9' | b'-' | b'+') => SignedExponent,
                    (SignedExponent, b'0'..=b'9') => SignedExponent,
                    (Exponent | SignedExponent, _) => return self.again(c),
                    (Zero, b'x' | b'X') => Hex,
                    (Zero, b'b' | b'B') => Binary,
                    (Zero | Octal, b'0'..=b'7') => Octal,
                    (Fraction, b'0'..=b'9') => Fraction,
                    (_, b'0'..=b'9') => Decimal,
                    (_, b'e' | b'E') => Exponent,
                    (Zero | Octal | Decimal, b'.') => Fraction,
                    _ => return self.again(c),
                };
                plain(Token::Number)
            }
        }
    }

    fn pure(&mut self, c: u8) -> (Token, usize) {
        let call = std::mem::take(&mut self.call);
        let token = match c {
            b'(' => return (Token::Round, call),
            b'[' => return (Token::Square, call),
            b')' => Token::Round,
            b']' => Token::Square,
            b'{' if self.depth > 0 => Token::Error,
            b'}' if self.depth > 0 => {
                self.depth -= 1;
                self.state = State::String(b'`');
                Token::Template
            }
            b'{' | b'}' => Token::Curly,
            b'`' | b'"' | b'\'' => {
                self.state = State::String(c);
                Token::Quote
            }
            b'/' => {
                self.state = State::Slash;
                Token::Operator
            }
            b'.' => {
                self.state = State::Dot;
                Token::Operator
            }
            b'0' => {
                self.state = State::Zero;
                Token::Number
            }
            b'1'..=b'9' => {
                self.state = State::Decimal;
                Token::Number
            }
            b'a'..=b'z' | b'A'..=b'Z' | b'_' | b'$' => {
                self.state = State::Word;
                self.word = vec![c];
                self.call = 1;
                Token::Identifier
            }
            _ if b"!%^&*-+=:;,?<>|~".contains(&c) => Token::Operator,
            _ if b" \n\r\x0b\x0c\t".contains(&c) => {
                if call > 0 {
                    self.call = call + 1;
                }
                Token::Space
            }
            _ => Token::Error,
        };
        (token, 0)
    }

    /// The character after a number in a string that belongs to the string again.
    fn after_escape(&mut self, quote: u8, c: u8) -> (Token, usize) {
        self.state = match c {
            b'\\' => State::StringEscape(quote),
            _ if c == quote => return self.end(Token::Quote),
            b'\n' if quote != b'`' => return self.end(Token::Error),
            _ => {
                self.state = State::String(quote);
                return (Token::Text, 0);
            }
        };
        (Token::Escape, 0)
    }

    fn end(&mut self, token: Token) -> (Token, usize) {
        self.state = State::Pure;
        (token, 0)
    }

    /// The character ends what was before it.
    fn again(&mut self, c: u8) -> (Token, usize) {
        self.state = State::Pure;
        self.pure(c)
    }
}
