// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

//! Real recursive-descent mathematical expression parser & evaluator.
//!
//! Supports:
//! - Proper precedence: `+`/`-`, `*`/`/`/`mod`, unary `-`/`+`, right-associative `^`, postfix `!`/`%`
//! - Parentheses & implicit multiplication (`2π`, `2(3+4)`, `(1+2)(3+4)`, `3sin(30)`)
//! - Functions: `sin`, `cos`, `tan`, `asin`, `acos`, `atan`, `sinh`, `cosh`, `tanh`,
//!   `ln`, `log` (base 10), `log10`, `log2`, `sqrt`, `cbrt`, `abs`, `exp`, `inv`
//! - Constants: `π`/`pi`, `e`
//! - Angle modes: Degrees (DEG) and Radians (RAD)
//! - Clean decimal formatting without IEEE-754 noise (`0.1 + 0.2 => "0.3"`).

use std::f64::consts::{E, PI};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AngleMode {
    Deg,
    Rad,
}

#[derive(Debug, Clone, PartialEq)]
pub enum EvalError {
    Empty,
    Syntax(String),
    DivisionByZero,
    Domain(String),
    Overflow,
}

impl std::fmt::Display for EvalError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            EvalError::Empty => write!(f, ""),
            EvalError::Syntax(s) => write!(f, "Syntax error: {s}"),
            EvalError::DivisionByZero => write!(f, "Division by zero"),
            EvalError::Domain(s) => write!(f, "Domain error: {s}"),
            EvalError::Overflow => write!(f, "Overflow"),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Token {
    Number(f64),
    Ident(String),
    Plus,
    Minus,
    Mul,
    Div,
    Pow,
    Mod,
    LParen,
    RParen,
    Bang,
    Percent,
    SqrtPrefix,
    CbrtPrefix,
}

fn tokenize(input: &str) -> Result<Vec<Token>, EvalError> {
    let chars: Vec<char> = input.chars().collect();
    let mut i = 0;
    let mut tokens = Vec::new();

    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() || c == ',' {
            i += 1;
            continue;
        }
        match c {
            '+' => {
                tokens.push(Token::Plus);
                i += 1;
            }
            '-' | '−' => {
                tokens.push(Token::Minus);
                i += 1;
            }
            '*' | '×' | '·' => {
                tokens.push(Token::Mul);
                i += 1;
            }
            '/' | '÷' => {
                tokens.push(Token::Div);
                i += 1;
            }
            '^' => {
                tokens.push(Token::Pow);
                i += 1;
            }
            '(' => {
                tokens.push(Token::LParen);
                i += 1;
            }
            ')' => {
                tokens.push(Token::RParen);
                i += 1;
            }
            '!' => {
                tokens.push(Token::Bang);
                i += 1;
            }
            '%' => {
                tokens.push(Token::Percent);
                i += 1;
            }
            '√' => {
                tokens.push(Token::SqrtPrefix);
                i += 1;
            }
            '∛' => {
                tokens.push(Token::CbrtPrefix);
                i += 1;
            }
            'π' => {
                tokens.push(Token::Ident("pi".into()));
                i += 1;
            }
            '²' => {
                tokens.push(Token::Pow);
                tokens.push(Token::Number(2.0));
                i += 1;
            }
            '³' => {
                tokens.push(Token::Pow);
                tokens.push(Token::Number(3.0));
                i += 1;
            }
            d if d.is_ascii_digit() || d == '.' => {
                let start = i;
                let mut seen_dot = d == '.';
                i += 1;
                while i < chars.len() {
                    let ch = chars[i];
                    if ch.is_ascii_digit() {
                        i += 1;
                    } else if ch == '.' && !seen_dot {
                        seen_dot = true;
                        i += 1;
                    } else {
                        break;
                    }
                }
                // Scientific notation e.g. 1.5E-3 or 2E6
                if i < chars.len() && chars[i] == 'E' {
                    let e_pos = i;
                    i += 1;
                    if i < chars.len() && (chars[i] == '+' || chars[i] == '-') {
                        i += 1;
                    }
                    let exp_start = i;
                    while i < chars.len() && chars[i].is_ascii_digit() {
                        i += 1;
                    }
                    if i == exp_start {
                        // Roll back if no exponent digits
                        i = e_pos;
                    }
                }
                let s: String = chars[start..i].iter().collect();
                let val = s
                    .parse::<f64>()
                    .map_err(|_| EvalError::Syntax(format!("Invalid number '{s}'")))?;
                tokens.push(Token::Number(val));
            }
            a if a.is_ascii_alphabetic() => {
                let start = i;
                i += 1;
                while i < chars.len() && chars[i].is_ascii_alphanumeric() {
                    i += 1;
                }
                let ident: String = chars[start..i].iter().collect::<String>().to_ascii_lowercase();
                if ident == "mod" {
                    tokens.push(Token::Mod);
                } else {
                    tokens.push(Token::Ident(ident));
                }
            }
            other => {
                return Err(EvalError::Syntax(format!("Unexpected character '{other}'")));
            }
        }
    }

    Ok(tokens)
}

struct Parser {
    tokens: Vec<Token>,
    pos: usize,
    mode: AngleMode,
}

impl Parser {
    fn new(tokens: Vec<Token>, mode: AngleMode) -> Self {
        Self {
            tokens,
            pos: 0,
            mode,
        }
    }

    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.pos)
    }

    fn next(&mut self) -> Option<Token> {
        let tok = self.tokens.get(self.pos).cloned();
        if tok.is_some() {
            self.pos += 1;
        }
        tok
    }

    /// expr := term (('+' | '-') term)*
    fn parse_expr(&mut self) -> Result<f64, EvalError> {
        let mut left = self.parse_term()?;
        while let Some(tok) = self.peek() {
            match tok {
                Token::Plus => {
                    self.next();
                    let right = self.parse_term()?;
                    left += right;
                }
                Token::Minus => {
                    self.next();
                    let right = self.parse_term()?;
                    left -= right;
                }
                _ => break,
            }
        }
        Ok(left)
    }

    /// term := unary (('*' | '/' | 'mod' | implicit-mul) unary)*
    fn parse_term(&mut self) -> Result<f64, EvalError> {
        let mut left = self.parse_unary()?;
        while let Some(tok) = self.peek() {
            match tok {
                Token::Mul => {
                    self.next();
                    let right = self.parse_unary()?;
                    left *= right;
                }
                Token::Div => {
                    self.next();
                    let right = self.parse_unary()?;
                    if right == 0.0 {
                        return Err(EvalError::DivisionByZero);
                    }
                    left /= right;
                }
                Token::Mod => {
                    self.next();
                    let right = self.parse_unary()?;
                    if right == 0.0 {
                        return Err(EvalError::DivisionByZero);
                    }
                    left %= right;
                }
                // Implicit multiplication: 2π, 2(3+4), (2)(3), 2sin(30), 2√9
                Token::LParen
                | Token::Ident(_)
                | Token::SqrtPrefix
                | Token::CbrtPrefix => {
                    let right = self.parse_unary()?;
                    left *= right;
                }
                _ => break,
            }
        }
        Ok(left)
    }

    /// unary := ('+' | '-' | '√' | '∛') unary | power
    fn parse_unary(&mut self) -> Result<f64, EvalError> {
        match self.peek() {
            Some(Token::Plus) => {
                self.next();
                self.parse_unary()
            }
            Some(Token::Minus) => {
                self.next();
                Ok(-self.parse_unary()?)
            }
            Some(Token::SqrtPrefix) => {
                self.next();
                let v = self.parse_unary()?;
                if v < 0.0 {
                    return Err(EvalError::Domain("Square root of negative number".into()));
                }
                Ok(v.sqrt())
            }
            Some(Token::CbrtPrefix) => {
                self.next();
                Ok(self.parse_unary()?.cbrt())
            }
            _ => self.parse_power(),
        }
    }

    /// power := postfix ('^' unary)?   (right-associative: 2^3^2 = 2^(3^2) = 512)
    fn parse_power(&mut self) -> Result<f64, EvalError> {
        let base = self.parse_postfix()?;
        if matches!(self.peek(), Some(Token::Pow)) {
            self.next();
            let exp = self.parse_unary()?;
            let res = base.powf(exp);
            if !res.is_finite() {
                return Err(EvalError::Domain("Invalid exponentiation".into()));
            }
            Ok(res)
        } else {
            Ok(base)
        }
    }

    /// postfix := primary ('!' | '%')*
    fn parse_postfix(&mut self) -> Result<f64, EvalError> {
        let mut val = self.parse_primary()?;
        loop {
            match self.peek() {
                Some(Token::Bang) => {
                    self.next();
                    val = factorial(val)?;
                }
                Some(Token::Percent) => {
                    self.next();
                    val /= 100.0;
                }
                _ => break,
            }
        }
        Ok(val)
    }

    /// primary := Number | '(' expr ')' | Ident '(' expr ')' | Constant
    fn parse_primary(&mut self) -> Result<f64, EvalError> {
        match self.next() {
            Some(Token::Number(n)) => Ok(n),
            Some(Token::LParen) => {
                let val = self.parse_expr()?;
                // Auto-close unmatched trailing '(' only if we reached EOF for live preview?
                // No: strict closing, live preview can auto-close before calling eval!
                match self.next() {
                    Some(Token::RParen) => Ok(val),
                    _ => Err(EvalError::Syntax("Missing closing ')'".into())),
                }
            }
            Some(Token::Ident(name)) => {
                if name == "pi" {
                    return Ok(PI);
                }
                if name == "e" && !matches!(self.peek(), Some(Token::LParen)) {
                    return Ok(E);
                }
                // Function call: requires '(' expr ')' or prefix unary argument (e.g. sin 30)
                let arg = if matches!(self.peek(), Some(Token::LParen)) {
                    self.next();
                    let inner = self.parse_expr()?;
                    match self.next() {
                        Some(Token::RParen) => inner,
                        _ => return Err(EvalError::Syntax("Missing ')' after function".into())),
                    }
                } else {
                    self.parse_unary()?
                };
                self.eval_func(&name, arg)
            }
            Some(tok) => Err(EvalError::Syntax(format!("Unexpected token {tok:?}"))),
            None => Err(EvalError::Syntax("Unexpected end of expression".into())),
        }
    }

    fn eval_func(&self, name: &str, x: f64) -> Result<f64, EvalError> {
        let to_rad = |v: f64| match self.mode {
            AngleMode::Deg => v.to_radians(),
            AngleMode::Rad => v,
        };
        let from_rad = |v: f64| match self.mode {
            AngleMode::Deg => v.to_degrees(),
            AngleMode::Rad => v,
        };

        let res = match name {
            "sin" => to_rad(x).sin(),
            "cos" => to_rad(x).cos(),
            "tan" => {
                let r = to_rad(x);
                if r.cos().abs() < 1e-15 {
                    return Err(EvalError::Domain("tan undefined".into()));
                }
                r.tan()
            }
            "asin" => {
                if !(-1.0..=1.0).contains(&x) {
                    return Err(EvalError::Domain("asin domain [-1, 1]".into()));
                }
                from_rad(x.asin())
            }
            "acos" => {
                if !(-1.0..=1.0).contains(&x) {
                    return Err(EvalError::Domain("acos domain [-1, 1]".into()));
                }
                from_rad(x.acos())
            }
            "atan" => from_rad(x.atan()),
            "sinh" => x.sinh(),
            "cosh" => x.cosh(),
            "tanh" => x.tanh(),
            "ln" => {
                if x <= 0.0 {
                    return Err(EvalError::Domain("ln domain x > 0".into()));
                }
                x.ln()
            }
            "log" | "log10" => {
                if x <= 0.0 {
                    return Err(EvalError::Domain("log domain x > 0".into()));
                }
                x.log10()
            }
            "log2" => {
                if x <= 0.0 {
                    return Err(EvalError::Domain("log2 domain x > 0".into()));
                }
                x.log2()
            }
            "sqrt" => {
                if x < 0.0 {
                    return Err(EvalError::Domain("sqrt domain x >= 0".into()));
                }
                x.sqrt()
            }
            "cbrt" => x.cbrt(),
            "abs" => x.abs(),
            "exp" => x.exp(),
            "inv" => {
                if x == 0.0 {
                    return Err(EvalError::DivisionByZero);
                }
                1.0 / x
            }
            _ => return Err(EvalError::Syntax(format!("Unknown function '{name}'"))),
        };

        if !res.is_finite() {
            return Err(EvalError::Overflow);
        }
        Ok(res)
    }
}

fn factorial(v: f64) -> Result<f64, EvalError> {
    if v < 0.0 || v.fract().abs() > 1e-12 {
        return Err(EvalError::Domain(
            "Factorial requires non-negative integer".into(),
        ));
    }
    let n = v.round() as u64;
    if n > 170 {
        return Err(EvalError::Overflow);
    }
    let mut acc = 1.0f64;
    for k in 2..=n {
        acc *= k as f64;
    }
    Ok(acc)
}

/// Evaluate a complete mathematical expression.
pub fn evaluate(expr: &str, mode: AngleMode) -> Result<f64, EvalError> {
    let trimmed = expr.trim();
    if trimmed.is_empty() {
        return Err(EvalError::Empty);
    }
    let tokens = tokenize(trimmed)?;
    if tokens.is_empty() {
        return Err(EvalError::Empty);
    }
    let mut parser = Parser::new(tokens, mode);
    let val = parser.parse_expr()?;
    if parser.pos < parser.tokens.len() {
        return Err(EvalError::Syntax("Unexpected trailing tokens".into()));
    }
    if !val.is_finite() {
        return Err(EvalError::Overflow);
    }
    Ok(val)
}

/// Evaluate a live in-progress expression (auto-closes open parentheses for preview).
pub fn evaluate_preview(expr: &str, mode: AngleMode) -> Option<f64> {
    let trimmed = expr.trim();
    if trimmed.is_empty() {
        return None;
    }
    let open = trimmed.chars().filter(|&c| c == '(').count();
    let close = trimmed.chars().filter(|&c| c == ')').count();
    let mut candidate = trimmed.to_string();
    for _ in 0..open.saturating_sub(close) {
        candidate.push(')');
    }
    evaluate(&candidate, mode).ok()
}

/// Formats a floating-point number cleanly with no IEEE-754 artifacts
/// (e.g. `0.1 + 0.2` => `"0.3"`, `sin(30°)` => `"0.5"`, `cos(90°)` => `"0"`).
pub fn format_number(val: f64) -> String {
    if !val.is_finite() {
        return "Error".into();
    }
    // Snap near-zero values (e.g. cos(90°), sin(π)) to exact 0
    if val.abs() < 1e-12 {
        return "0".into();
    }

    let abs = val.abs();
    // Use scientific notation for very large or very small magnitudes
    if abs >= 1e12 || abs < 1e-9 {
        let s = format!("{val:.10e}");
        // Strip trailing zeros in mantissa before 'e'
        if let Some((mant, exp)) = s.split_once('e') {
            let trimmed = trim_decimal_zeros(mant);
            return format!("{trimmed}e{exp}");
        }
        return s;
    }

    // Round to 12 significant digits to eliminate 0.30000000000000004 artifacts
    let digits_before = if abs >= 1.0 {
        (abs.log10().floor() as i32 + 1).max(1)
    } else {
        0
    };
    let decimals = (12 - digits_before).clamp(0, 12) as usize;
    let formatted = format!("{val:.decimals$}");
    let clean = trim_decimal_zeros(&formatted);
    if clean == "-0" {
        "0".into()
    } else {
        clean
    }
}

fn trim_decimal_zeros(s: &str) -> String {
    if !s.contains('.') {
        return s.to_string();
    }
    let trimmed = s.trim_end_matches('0').trim_end_matches('.');
    trimmed.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn eval_str(expr: &str, mode: AngleMode) -> String {
        format_number(evaluate(expr, mode).unwrap())
    }

    #[test]
    fn test_basic_precedence_and_float_cleanup() {
        assert_eq!(eval_str("0.1 + 0.2", AngleMode::Deg), "0.3");
        assert_eq!(eval_str("2 + 3 × 4", AngleMode::Deg), "14");
        assert_eq!(eval_str("(2 + 3) × 4", AngleMode::Deg), "20");
        assert_eq!(eval_str("10 ÷ 4", AngleMode::Deg), "2.5");
        assert_eq!(eval_str("100 - 37.5", AngleMode::Deg), "62.5");
    }

    #[test]
    fn test_unary_and_power_associativity() {
        assert_eq!(eval_str("-5 + 12", AngleMode::Deg), "7");
        assert_eq!(eval_str("2^3^2", AngleMode::Deg), "512");
        assert_eq!(eval_str("-2^2", AngleMode::Deg), "-4");
        assert_eq!(eval_str("(-2)^2", AngleMode::Deg), "4");
        assert_eq!(eval_str("5²", AngleMode::Deg), "25");
    }

    #[test]
    fn test_scientific_functions_deg_and_rad() {
        assert_eq!(eval_str("sin(30)", AngleMode::Deg), "0.5");
        assert_eq!(eval_str("cos(90)", AngleMode::Deg), "0");
        assert_eq!(eval_str("tan(45)", AngleMode::Deg), "1");
        assert_eq!(eval_str("asin(0.5)", AngleMode::Deg), "30");
        assert_eq!(eval_str("acos(0)", AngleMode::Deg), "90");
        assert_eq!(eval_str("atan(1)", AngleMode::Deg), "45");
        assert_eq!(eval_str("sin(π/2)", AngleMode::Rad), "1");
        assert_eq!(eval_str("ln(e)", AngleMode::Rad), "1");
        assert_eq!(eval_str("log(1000)", AngleMode::Rad), "3");
        assert_eq!(eval_str("√144", AngleMode::Deg), "12");
        assert_eq!(eval_str("inv(4)", AngleMode::Deg), "0.25");
    }

    #[test]
    fn test_factorial_percent_implicit_mul() {
        assert_eq!(eval_str("5!", AngleMode::Deg), "120");
        assert_eq!(eval_str("0!", AngleMode::Deg), "1");
        assert_eq!(eval_str("50%", AngleMode::Deg), "0.5");
        assert_eq!(eval_str("2(3+4)", AngleMode::Deg), "14");
        assert_eq!(eval_str("(2+3)(4+5)", AngleMode::Deg), "45");
        assert_eq!(eval_str("2π", AngleMode::Rad), "6.28318530718");
    }

    #[test]
    fn test_errors() {
        assert_eq!(evaluate("5 ÷ 0", AngleMode::Deg), Err(EvalError::DivisionByZero));
        assert!(matches!(evaluate("√(-1)", AngleMode::Deg), Err(EvalError::Domain(_))));
        assert!(matches!(evaluate("(-3)!", AngleMode::Deg), Err(EvalError::Domain(_))));
        assert!(matches!(evaluate("ln(0)", AngleMode::Deg), Err(EvalError::Domain(_))));
    }

    #[test]
    fn test_live_preview_autoclose() {
        assert_eq!(
            format_number(evaluate_preview("sin(30", AngleMode::Deg).unwrap()),
            "0.5"
        );
        assert_eq!(
            format_number(evaluate_preview("2*(3+4", AngleMode::Deg).unwrap()),
            "14"
        );
    }
}
