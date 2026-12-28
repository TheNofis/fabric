//! The calculator: Python's arithmetic and `math`, as people type it ("2+2*3", "sqrt(2)^2", "10 % 3").

use std::f64::consts;

/// Python's number tower as far as the launcher needs it: whole numbers stay exact.
#[derive(Debug, Clone, Copy)]
enum Num {
    Int(i128),
    Float(f64),
}
use Num::{Float, Int};

impl Num {
    fn float(self) -> f64 {
        match self { Int(n) => n as f64, Float(x) => x }
    }
}

/// The result of an arithmetic query, or `None`; "42" or "pi" alone is not a calculation.
pub fn calc(query: &str) -> Option<String> {
    if query.chars().count() > 512 {
        return None;
    }
    let text = query.trim().replace('^', "**").replace('×', "*");
    let mut parser = Parser { text: text.as_bytes(), at: 0, depth: 0, computed: false };
    let value = parser.sum()?;
    if parser.peek().is_some() || !parser.computed {
        return None;
    }
    Some(match value { Int(n) => n.to_string(), Float(x) => general(x) })
}

/// Python's format(x, ".12g").
fn general(x: f64) -> String {
    let scientific = format!("{x:.11e}");
    let (digits, exponent) = scientific.split_once('e').unwrap_or((&scientific, "0"));
    let exponent: i32 = exponent.parse().unwrap_or(0);
    let trim = |text: &str| if text.contains('.') { text.trim_end_matches('0').trim_end_matches('.').to_owned() } else { text.to_owned() };
    if (-4..12).contains(&exponent) {
        trim(&format!("{x:.*}", (11 - exponent) as usize))
    } else {
        format!("{}e{}{:02}", trim(digits), if exponent < 0 { '-' } else { '+' }, exponent.abs())
    }
}

/// `None` anywhere means "not a calculation": bad syntax, an unknown name, a result that is not a finite number.
struct Parser<'a> {
    text: &'a [u8],
    at: usize,
    depth: u32,
    computed: bool,
}

impl Parser<'_> {
    fn peek(&mut self) -> Option<u8> {
        while matches!(self.text.get(self.at), Some(b' ' | b'\t')) {
            self.at += 1;
        }
        self.text.get(self.at).copied()
    }

    fn eat(&mut self, token: &str) -> bool {
        self.peek();
        let found = self.text[self.at..].starts_with(token.as_bytes());
        if found {
            self.at += token.len();
        }
        found
    }

    fn sum(&mut self) -> Option<Num> {
        let mut left = self.product()?;
        loop {
            let operator = if self.eat("+") { b'+' } else if self.eat("-") { b'-' } else { return Some(left) };
            let right = self.product()?;
            left = self.done(binary(operator, left, right)?)?;
        }
    }

    fn product(&mut self) -> Option<Num> {
        let mut left = self.factor()?;
        loop {
            // "**" cannot be next: factor() has taken it
            let operator = if self.eat("*") { b'*' } else if self.eat("//") { b'f' } else if self.eat("/") { b'/' } else if self.eat("%") { b'%' } else { return Some(left) };
            let right = self.factor()?;
            left = self.done(binary(operator, left, right)?)?;
        }
    }

    /// Signs and powers: -2**2 is -(2**2), 2**-1 works. Every nesting passes here, so the depth is limited here.
    fn factor(&mut self) -> Option<Num> {
        self.depth += 1;
        if self.depth > 200 {
            return None;
        }
        let value = if self.eat("-") {
            let value = match self.factor()? { Int(n) => Int(n.checked_neg()?), Float(x) => Float(-x) };
            self.done(value)?
        } else if self.eat("+") {
            let value = self.factor()?;
            self.done(value)?
        } else {
            let base = self.atom()?;
            if self.eat("**") {
                let exponent = self.factor()?;
                self.done(power(base, exponent)?)?
            } else {
                base
            }
        };
        self.depth -= 1;
        Some(value)
    }

    fn atom(&mut self) -> Option<Num> {
        match self.peek()? {
            b'(' => {
                self.at += 1;
                let value = self.sum()?;
                self.eat(")").then_some(value)
            }
            b'0'..=b'9' | b'.' => self.number(),
            b'a'..=b'z' => {
                let start = self.at;
                while self.text.get(self.at).is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_') {
                    self.at += 1;
                }
                let name = str::from_utf8(&self.text[start..self.at]).ok()?;
                if !self.eat("(") {
                    return Some(Float(match name { "pi" => consts::PI, "e" => consts::E, "tau" => consts::TAU, _ => return None }));
                }
                let mut arguments = Vec::new();
                while !self.eat(")") {
                    arguments.push(self.sum()?);
                    if !self.eat(",") {
                        if !self.eat(")") {
                            return None;
                        }
                        break;
                    }
                }
                self.done(call(name, &arguments)?)
            }
            _ => None,
        }
    }

    /// Python's literals: 1_000, 0x1F, .5, 5., 1e-3.
    fn number(&mut self) -> Option<Num> {
        let start = self.at;
        let radix = match self.text.get(start..start + 2) {
            Some(b"0x" | b"0X") => 16,
            Some(b"0o" | b"0O") => 8,
            Some(b"0b" | b"0B") => 2,
            _ => 10,
        };
        if radix != 10 {
            self.at += 2;
            self.eat_raw(b'_');
            let digits = self.digits(radix);
            return i128::from_str_radix(&digits, radix).ok().map(Int);
        }
        let whole = self.digits(10);
        let mut text = whole.clone();
        let mut float = false;
        if self.eat_raw(b'.') {
            float = true;
            text = format!("{whole}.{}", self.digits(10));
        }
        let before = self.at;
        if self.eat_raw(b'e') || self.eat_raw(b'E') {
            let sign = if self.eat_raw(b'-') { "-" } else { self.eat_raw(b'+'); "" };
            let exponent = self.digits(10);
            if exponent.is_empty() {
                self.at = before; // the "e" is left over, and nothing accepts it
            } else {
                float = true;
                text = format!("{text}e{sign}{exponent}");
            }
        }
        if float {
            return text.parse().ok().filter(|x: &f64| x.is_finite()).map(Float);
        }
        if whole.starts_with('0') && whole.bytes().any(|c| c != b'0') {
            return None; // Python refuses 010
        }
        whole.parse().ok().map(Int)
    }

    fn eat_raw(&mut self, byte: u8) -> bool {
        let found = self.text.get(self.at) == Some(&byte);
        self.at += usize::from(found);
        found
    }

    /// Digits without their single underscores.
    fn digits(&mut self, radix: u32) -> String {
        let is_digit = |at: usize| self.text.get(at).is_some_and(|c| (*c as char).is_digit(radix));
        let (mut at, mut digits) = (self.at, String::new());
        loop {
            if is_digit(at) {
                digits.push(self.text[at] as char);
                at += 1;
            } else if !digits.is_empty() && self.text.get(at) == Some(&b'_') && is_digit(at + 1) {
                at += 1;
            } else {
                break;
            }
        }
        self.at = at;
        digits
    }

    /// The result of an operation, if it is a number to go on with.
    fn done(&mut self, value: Num) -> Option<Num> {
        self.computed = true;
        value.float().is_finite().then_some(value)
    }
}

fn binary(operator: u8, left: Num, right: Num) -> Option<Num> {
    if let (Int(a), Int(b)) = (left, right) {
        // whole numbers round down, like Python's
        let down = |quotient: i128| if a % b != 0 && (a < 0) != (b < 0) { quotient - 1 } else { quotient };
        match operator {
            b'+' => return a.checked_add(b).map(Int),
            b'-' => return a.checked_sub(b).map(Int),
            b'*' => return a.checked_mul(b).map(Int),
            b'f' => return a.checked_div(b).map(down).map(Int),
            b'%' => return a.checked_rem(b).map(|rest| Int(if rest != 0 && (rest < 0) != (b < 0) { rest + b } else { rest })),
            _ => {}
        }
    }
    let (a, b) = (left.float(), right.float());
    Some(Float(match operator {
        b'+' => a + b,
        b'-' => a - b,
        b'*' => a * b,
        _ if b == 0.0 => return None,
        b'/' => a / b,
        operator => {
            let mut rest = a % b;
            let mut quotient = (a - rest) / b;
            if rest != 0.0 && (rest < 0.0) != (b < 0.0) {
                rest += b;
                quotient -= 1.0;
            }
            match (operator, rest, quotient) {
                (b'%', 0.0, _) => 0f64.copysign(b),
                (b'%', ..) => rest,
                (_, _, 0.0) => 0f64.copysign(a / b),
                _ => quotient.round(),
            }
        }
    }))
}

fn power(base: Num, exponent: Num) -> Option<Num> {
    if exponent.float().abs() > 1000.0 {
        return None;
    }
    match (base, exponent) {
        (Int(a), Int(b)) if b >= 0 => a.checked_pow(b as u32).map(Int),
        _ => Some(Float(base.float().powf(exponent.float()))),
    }
}

fn gcd(a: i128, b: i128) -> i128 {
    if b == 0 { a } else { gcd(b, a % b) }
}

/// The numbers of Python's `math`. A domain error comes out as NaN or infinity, which `done` refuses.
fn call(name: &str, arguments: &[Num]) -> Option<Num> {
    if matches!(name, "factorial" | "comb" | "perm") && arguments.iter().any(|a| a.float().abs() > 1000.0) {
        return None;
    }
    match (name, arguments) {
        ("factorial" | "perm", [Int(n)]) if *n >= 0 => return (1..=*n).try_fold(1i128, |product, k| product.checked_mul(k)).map(Int),
        ("perm", [Int(n), Int(k)]) if *n >= 0 && *k >= 0 => return (0..*k).try_fold(1i128, |product, i| product.checked_mul(n - i)).map(Int),
        ("comb", [Int(n), Int(k)]) if *n >= 0 && *k > *n => return Some(Int(0)),
        ("comb", [Int(n), Int(k)]) if *n >= 0 && *k >= 0 => {
            // divided first, so nothing on the way is larger than the result
            return (0..*k.min(&(n - k))).try_fold(1i128, |chosen, i| {
                let common = gcd(chosen, i + 1);
                (chosen / common).checked_mul((n - i) / ((i + 1) / common))
            }).map(Int);
        }
        ("isqrt", [Int(n)]) => return n.checked_isqrt().map(Int),
        ("gcd" | "lcm", _) => {
            return arguments.iter().try_fold(i128::from(name == "lcm"), |a, b| {
                let Int(b) = b else { return None };
                let (b, common) = (b.checked_abs()?, gcd(a, b.checked_abs()?));
                if name == "gcd" { Some(common) } else if common == 0 { Some(0) } else { (a / common).checked_mul(b) }
            }).map(Int);
        }
        ("ceil" | "floor" | "trunc", [Int(n)]) => return Some(Int(*n)),
        ("ceil" | "floor" | "trunc", [Float(x)]) => {
            let whole = match name { "ceil" => x.ceil(), "floor" => x.floor(), _ => x.trunc() };
            return (whole.abs() < i128::MAX as f64).then_some(Int(whole as i128));
        }
        ("ldexp", [x, Int(n)]) => return Some(Float(libm::ldexp(x.float(), (*n).clamp(-10_000, 10_000) as i32))),
        _ => {}
    }
    let floats: Vec<f64> = arguments.iter().map(|a| a.float()).collect();
    Some(Float(match (name, floats.as_slice()) {
        ("acos", [x]) => x.acos(),
        ("acosh", [x]) => x.acosh(),
        ("asin", [x]) => x.asin(),
        ("asinh", [x]) => x.asinh(),
        ("atan", [x]) => x.atan(),
        ("atan2", [y, x]) => y.atan2(*x),
        ("atanh", [x]) => x.atanh(),
        ("cbrt", [x]) => x.cbrt(),
        ("copysign", [x, y]) => x.copysign(*y),
        ("cos", [x]) => x.cos(),
        ("cosh", [x]) => x.cosh(),
        ("degrees", [x]) => x.to_degrees(),
        ("erf", [x]) => libm::erf(*x),
        ("erfc", [x]) => libm::erfc(*x),
        ("exp", [x]) => x.exp(),
        ("exp2", [x]) => x.exp2(),
        ("expm1", [x]) => x.exp_m1(),
        ("fabs", [x]) => x.abs(),
        ("fma", [x, y, z]) => x.mul_add(*y, *z),
        ("fmod", [x, y]) => x % y,
        ("gamma", [x]) => libm::tgamma(*x),
        ("hypot", all) => all.iter().fold(0.0, |length, x| x.hypot(length)),
        ("lgamma", [x]) => libm::lgamma(*x),
        ("log", [x]) => x.ln(),
        ("log", [x, base]) if *base > 0.0 => x.ln() / base.ln(),
        ("log10", [x]) => x.log10(),
        ("log1p", [x]) => x.ln_1p(),
        ("log2", [x]) => x.log2(),
        ("nextafter", [x, y]) => libm::nextafter(*x, *y),
        ("pow", [x, y]) => x.powf(*y),
        ("radians", [x]) => x.to_radians(),
        ("remainder", [x, y]) => libm::remainder(*x, *y),
        ("sin", [x]) => x.sin(),
        ("sinh", [x]) => x.sinh(),
        ("sqrt", [x]) => x.sqrt(),
        ("tan", [x]) => x.tan(),
        ("tanh", [x]) => x.tanh(),
        ("ulp", [x]) => x.abs().next_up() - x.abs(),
        _ => return None,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Expected values come from Python's launcher.calc.
    #[test]
    fn same_results_as_python() {
        for (query, result) in [
            ("2+2*3", "8"), ("2^10", "1024"), ("10/4", "2.5"), ("sqrt(16)", "4"), ("-3", "-3"), ("(1+2)*pi", "9.42477796077"),
            ("-2**2", "-4"), ("2^3^2", "512"), ("2**-1", "0.5"), ("2 × 3", "6"), ("2××3", "8"), ("10 % 3", "1"), ("-7//2", "-4"), ("-7%3", "2"),
            ("7%-3", "-2"), ("-7.5//2", "-4"), ("-7.5%2", "0.5"), ("0.1+0.2", "0.3"), ("1/3", "0.333333333333"), ("1e20*1.0", "1e+20"), ("1/3e5", "3.33333333333e-06"),
            ("1e11+0.0", "100000000000"), ("1e12+0.0", "1e+12"), ("2^100", "1267650600228229401496703205376"), ("1_000*0x1F", "31000"), (".5+5.", "5.5"),
            ("factorial(20)", "2432902008176640000"), ("comb(130,65)", "95067625827960698145584333020095113100"), ("comb(5,7)", "0"), ("comb(7,5)", "21"), ("perm(5,2)", "20"), ("perm(2,5)", "0"),
            ("gcd(12,18,8)", "2"), ("lcm(4,6)", "12"), ("isqrt(17)", "4"), ("floor(-2.5)", "-3"), ("hypot(3,4)", "5"), ("log(8,2)", "3"), ("atan2(1,1)", "0.785398163397"),
            ("gamma(5)", "24"), ("erf(1)", "0.84270079295"), ("remainder(7,4)", "-1"), ("ldexp(3,4)", "48"), ("pow(2,3,)", "8"), ("+(5)", "5"), ("-0.0", "-0"), ("5--3", "8"),
        ] {
            assert_eq!(calc(query).as_deref(), Some(result), "{query}");
        }
        assert_eq!(calc(&format!("{}1", "1+".repeat(255))).as_deref(), Some("256"));
    }

    #[test]
    fn refusals() {
        for query in [
            "42", "pi", "(42)", "firefox", "", "9**9**9", "1/0", "1//0", "1.0%0", "sqrt(-1)", "__import__('os')", "(-8)**0.5", "factorial(10**6)", "frexp(8)", "modf(1.2)",
            "factorial(1000)^2", "((9^999)^999)^999", "2+", "2 2", "2pi", "010+1", "1__0+1", "1e+", "* 2", "2* *3", "sqrt", "sqrt(4", "sqrt(,)", "isqrt(4.0)", "gcd(1.5)", "inf-inf",
            "1e308*10", "0**-1", "log(0)", "log(2,0)", "2(3)", "1j*2", "0x+1", "é+1", "2^2000", "1.01^2000", "isfinite(2)", "170141183460469231731687303715884105727+1",
        ] {
            assert_eq!(calc(query), None, "{query}");
        }
        for query in ["1+".repeat(300) + "1", "(".repeat(255), "-".repeat(500) + "1", "2^".repeat(250) + "1"] {
            assert_eq!(calc(&query), None);
        }
    }
}
