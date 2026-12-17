// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

//! Lightweight inline arithmetic expression evaluator for KRunner search.

/// Evaluates simple arithmetic expressions (`+`, `-`, `*`, `/`, parentheses)
/// for KRunner's inline calculator result.
pub fn eval_simple_math(input: &str) -> Option<f64> {
    let trimmed = input.trim().trim_start_matches('=').trim();
    if trimmed.is_empty() {
        return None;
    }
    let has_op = trimmed
        .chars()
        .skip(1)
        .any(|c| matches!(c, '+' | '-' | '*' | '/'));
    if !has_op
        || !trimmed.chars().all(|c| {
            c.is_ascii_digit() || matches!(c, '.' | '+' | '-' | '*' | '/' | '(' | ')' | ' ')
        })
    {
        return None;
    }

    struct Parser<'a> {
        bytes: &'a [u8],
        pos: usize,
    }

    impl<'a> Parser<'a> {
        fn skip_ws(&mut self) {
            while self.pos < self.bytes.len() && self.bytes[self.pos] == b' ' {
                self.pos += 1;
            }
        }

        fn parse_expr(&mut self) -> Option<f64> {
            let mut val = self.parse_term()?;
            loop {
                self.skip_ws();
                match self.bytes.get(self.pos).copied() {
                    Some(b'+') => {
                        self.pos += 1;
                        val += self.parse_term()?;
                    }
                    Some(b'-') => {
                        self.pos += 1;
                        val -= self.parse_term()?;
                    }
                    _ => return Some(val),
                }
            }
        }

        fn parse_term(&mut self) -> Option<f64> {
            let mut val = self.parse_factor()?;
            loop {
                self.skip_ws();
                match self.bytes.get(self.pos).copied() {
                    Some(b'*') => {
                        self.pos += 1;
                        val *= self.parse_factor()?;
                    }
                    Some(b'/') => {
                        self.pos += 1;
                        let rhs = self.parse_factor()?;
                        if rhs == 0.0 {
                            return None;
                        }
                        val /= rhs;
                    }
                    _ => return Some(val),
                }
            }
        }

        fn parse_factor(&mut self) -> Option<f64> {
            self.skip_ws();
            match self.bytes.get(self.pos).copied() {
                Some(b'-') => {
                    self.pos += 1;
                    Some(-self.parse_factor()?)
                }
                Some(b'+') => {
                    self.pos += 1;
                    self.parse_factor()
                }
                Some(b'(') => {
                    self.pos += 1;
                    let val = self.parse_expr()?;
                    self.skip_ws();
                    if self.bytes.get(self.pos) != Some(&b')') {
                        return None;
                    }
                    self.pos += 1;
                    Some(val)
                }
                _ => {
                    let start = self.pos;
                    while self.pos < self.bytes.len()
                        && (self.bytes[self.pos].is_ascii_digit() || self.bytes[self.pos] == b'.')
                    {
                        self.pos += 1;
                    }
                    if self.pos == start {
                        return None;
                    }
                    std::str::from_utf8(&self.bytes[start..self.pos])
                        .ok()?
                        .parse::<f64>()
                        .ok()
                }
            }
        }
    }

    let mut parser = Parser {
        bytes: trimmed.as_bytes(),
        pos: 0,
    };
    let val = parser.parse_expr()?;
    parser.skip_ws();
    if parser.pos == parser.bytes.len() && val.is_finite() {
        Some(val)
    } else {
        None
    }
}

/// Formats a numeric calculator result without trailing fractional zeros.
pub fn format_math_result(val: f64) -> String {
    if (val - val.round()).abs() < 1e-9 && val.abs() < 1e15 {
        format!("{}", val.round() as i64)
    } else {
        format!("{val:.6}")
            .trim_end_matches('0')
            .trim_end_matches('.')
            .to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn basic_arithmetic_and_precedence() {
        assert_eq!(eval_simple_math("2 + 3 * 4"), Some(14.0));
        assert_eq!(eval_simple_math("(2 + 3) * 4"), Some(20.0));
        assert_eq!(eval_simple_math("= 100 / 4 - 5"), Some(20.0));
        assert_eq!(eval_simple_math("-5 + 12"), Some(7.0));
        assert_eq!(eval_simple_math("10 / (2 + 3) * 2.5"), Some(5.0));
    }

    #[test]
    fn rejects_invalid_or_non_math_queries() {
        assert_eq!(eval_simple_math(""), None);
        assert_eq!(eval_simple_math("42"), None);
        assert_eq!(eval_simple_math("firefox"), None);
        assert_eq!(eval_simple_math("1 / 0"), None);
        assert_eq!(eval_simple_math("(2 + 3"), None);
        assert_eq!(eval_simple_math("2 + 3)"), None);
    }

    #[test]
    fn formats_integers_and_decimals_cleanly() {
        assert_eq!(format_math_result(14.0), "14");
        assert_eq!(format_math_result(-7.0), "-7");
        assert_eq!(format_math_result(2.5), "2.5");
        assert_eq!(format_math_result(1.0 / 3.0), "0.333333");
    }
}
