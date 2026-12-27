//! Exact arithmetic, so sums never cost an AI call.
//!
//! [`answer`] returns `None` for anything it does not fully understand. Values
//! are fractions of `i128`; an overflow also returns `None`, so work is bounded.

const MAX_CHARS: usize = 200;
const MAX_EXPONENT: i128 = 200;

#[derive(Clone, Copy, PartialEq, Debug)]
struct Fraction {
    top: i128,
    bottom: i128, // Always positive, and in lowest terms with `top`.
}

enum Failure {
    NotArithmetic,
    DividesByZero,
}
use Failure::{DividesByZero, NotArithmetic};

type Parsed = Result<Fraction, Failure>;

fn gcd(a: u128, b: u128) -> u128 {
    if b == 0 { a } else { gcd(b, a % b) }
}

impl Fraction {
    fn new(top: i128, bottom: i128) -> Parsed {
        if bottom == 0 {
            return Err(DividesByZero);
        }
        let shared = i128::try_from(gcd(top.unsigned_abs(), bottom.unsigned_abs()))
            .map_err(|_| NotArithmetic)?;
        let (top, bottom) = (top / shared, bottom / shared);
        if bottom > 0 {
            return Ok(Self { top, bottom });
        }
        match (top.checked_neg(), bottom.checked_neg()) {
            (Some(top), Some(bottom)) => Ok(Self { top, bottom }),
            _ => Err(NotArithmetic),
        }
    }

    fn negate(self) -> Parsed {
        let top = self.top.checked_neg().ok_or(NotArithmetic)?;
        Ok(Self { top, ..self })
    }

    fn add(self, other: Self) -> Parsed {
        let sum = || {
            let left = self.top.checked_mul(other.bottom)?;
            let right = other.top.checked_mul(self.bottom)?;
            Some((left.checked_add(right)?, self.bottom.checked_mul(other.bottom)?))
        };
        let (top, bottom) = sum().ok_or(NotArithmetic)?;
        Self::new(top, bottom)
    }

    fn multiply(self, other: Self) -> Parsed {
        let top = self.top.checked_mul(other.top).ok_or(NotArithmetic)?;
        let bottom = self.bottom.checked_mul(other.bottom).ok_or(NotArithmetic)?;
        Self::new(top, bottom)
    }

    fn invert(self) -> Parsed {
        Self::new(self.bottom, self.top)
    }

    fn power(self, exponent: Self) -> Parsed {
        if exponent.bottom != 1 || !(-MAX_EXPONENT..=MAX_EXPONENT).contains(&exponent.top) {
            return Err(NotArithmetic);
        }
        let base = if exponent.top < 0 { self.invert()? } else { self };
        let mut result = Self { top: 1, bottom: 1 };
        for _ in 0..exponent.top.abs() {
            result = result.multiply(base)?;
        }
        Ok(result)
    }

    fn display(self) -> String {
        if self.bottom == 1 {
            return self.top.to_string();
        }
        // A decimal ends exactly when the denominator divides a power of ten.
        let mut scale: i128 = 1;
        for places in 1..=15usize {
            scale *= 10;
            if scale % self.bottom == 0
                && let Some(digits) = self.top.checked_mul(scale / self.bottom)
            {
                let sign = if digits < 0 { "-" } else { "" };
                let digits = format!("{:0>width$}", digits.unsigned_abs(), width = places + 1);
                let (whole, part) = digits.split_at(digits.len() - places);
                return format!("{sign}{whole}.{part}");
            }
        }
        format!("about {}", self.top as f64 / self.bottom as f64)
    }
}

struct Parser<'a> {
    rest: &'a str,
    operators: usize,
}

impl Parser<'_> {
    fn peek(&mut self) -> Option<char> {
        self.rest = self.rest.trim_start();
        self.rest.chars().next()
    }

    fn accept(&mut self, symbol: &str) -> bool {
        self.peek();
        let Some(rest) = self.rest.strip_prefix(symbol) else {
            return false;
        };
        self.rest = rest;
        true
    }

    fn sum(&mut self) -> Parsed {
        let mut value = self.product()?;
        loop {
            if self.accept("+") {
                value = value.add(self.product()?)?;
            } else if self.accept("-") {
                value = value.add(self.product()?.negate()?)?;
            } else {
                return Ok(value);
            }
            self.operators += 1;
        }
    }

    fn product(&mut self) -> Parsed {
        let mut value = self.signed()?;
        loop {
            if self.accept("*") || self.accept("×") {
                value = value.multiply(self.signed()?)?;
            } else if self.accept("/") || self.accept("÷") {
                value = value.multiply(self.signed()?.invert()?)?;
            } else {
                return Ok(value);
            }
            self.operators += 1;
        }
    }

    fn signed(&mut self) -> Parsed {
        if self.accept("-") {
            return self.signed()?.negate();
        }
        if self.accept("+") {
            return self.signed();
        }
        let base = self.atom()?;
        if self.accept("^") || self.accept("**") {
            self.operators += 1;
            return base.power(self.signed()?);
        }
        Ok(base)
    }

    fn atom(&mut self) -> Parsed {
        if self.accept("(") {
            let value = self.sum()?;
            return if self.accept(")") { Ok(value) } else { Err(NotArithmetic) };
        }
        self.peek();
        let end =
            self.rest.find(|c: char| !c.is_ascii_digit() && c != '.').unwrap_or(self.rest.len());
        let (number, rest) = self.rest.split_at(end);
        self.rest = rest;
        let (whole, part) = number.split_once('.').unwrap_or((number, ""));
        if whole.is_empty() || part.contains('.') || (part.is_empty() && number.contains('.')) {
            return Err(NotArithmetic);
        }
        let top = format!("{whole}{part}").parse().map_err(|_| NotArithmetic)?;
        let places = u32::try_from(part.len()).map_err(|_| NotArithmetic)?;
        Fraction::new(top, 10i128.checked_pow(places).ok_or(NotArithmetic)?)
    }
}

pub fn answer(text: &str) -> Option<String> {
    let text = text.trim_end_matches(['=', ' ']);
    if text.len() > MAX_CHARS {
        return None;
    }
    let mut parser = Parser { rest: text, operators: 0 };
    match parser.sum() {
        Ok(value) if parser.peek().is_none() && parser.operators > 0 => Some(value.display()),
        Err(DividesByZero) if parser.peek().is_none() => {
            Some("That divides by zero, so it has no answer.".into())
        }
        _ => None, // Not a sum, leftover text, or a bare number.
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn known_sums() {
        for (sum, expected) in [
            ("0.1+0.2", "0.3"),
            ("2 + 3 * 4", "14"),
            ("(2+3)*4 =", "20"),
            ("-2^2", "-4"),
            ("2^-2", "0.25"),
            ("2^3^2", "512"),
            ("10/4", "2.5"),
            ("-1/8", "-0.125"),
            ("1/0", "That divides by zero, so it has no answer."),
        ] {
            assert_eq!(answer(sum).as_deref(), Some(expected), "{sum}");
        }
        assert!(answer("1/3").is_some_and(|a| a.starts_with("about 0.3333")));
    }

    #[test]
    fn declines_what_is_not_a_sum() {
        let long = "1+".repeat(150) + "1";
        for text in [
            "",
            "42",
            "1+",
            "(1+2",
            "1 2",
            "1..2+1",
            "1.+2",
            "2^999",
            "2^0.5",
            "9^200",
            "1/0 or not",
            &long,
        ] {
            assert_eq!(answer(text), None, "{text}");
        }
    }

    proptest! {
        #[test]
        fn never_panics(text in "\\PC{0,250}") {
            let _ = answer(&text);
        }
        #[test]
        fn never_panics_on_symbols(text in "[-+*/^(). 0-9]{0,200}") {
            let _ = answer(&text);
        }
        #[test]
        fn matches_integer_arithmetic(
            a in -99_999i128..99_999, b in -99_999i128..99_999, c in 1i128..999,
        ) {
            prop_assert_eq!(answer(&format!("({a}) + ({b}) * {c}")), Some((a + b * c).to_string()));
            prop_assert_eq!(answer(&format!("{} / {c}", a * c)), Some(a.to_string()));
        }
    }
}
