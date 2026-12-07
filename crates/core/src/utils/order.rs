// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

// This is based on https://github.com/rocicorp/fractional-indexing which itself is based
// on https://observablehq.com/@dgreensp/implementing-fractional-indexing

use crate::utils::error::LateriteError;

pub const DIGITS: &str = "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";

// `a` may be empty string, `b` is null or non-empty string.
// `a < b` lexicographically if `b` is non-null.
// no trailing zeros allowed.
// digits is a string such as '0123456789' for base 10.  Digits must be in
// ascending character code order!
fn midpoint(a: &str, b: Option<&str>, digits: &str) -> Result<String, LateriteError> {
    let zero = digits.chars().next().unwrap();

    if let Some(b) = b {
        if a >= b {
            return Err(LateriteError {
                message: format!("{} >= {}", a, b),
                error: "invalid-order".to_string(),
            });
        }
    }

    if a.ends_with(zero) || b.map_or(false, |b| b.ends_with(zero)) {
        return Err(LateriteError {
            message: "trailing zero".to_string(),
            error: "invalid-order".to_string(),
        });
    }

    if let Some(b) = b {
        // remove longest common prefix.  pad `a` with 0s as we
        // go.  note that we don't need to pad `b`, because it can't
        // end before `a` while traversing the common prefix.
        let mut n = 0;
        let a_chars: Vec<char> = a.chars().collect();
        let b_chars: Vec<char> = b.chars().collect();
        while a_chars.get(n).copied().unwrap_or(zero) == b_chars[n] {
            n += 1;
            if n >= b_chars.len() {
                break;
            }
        }
        if n > 0 {
            let prefix = &b[..b.char_indices().nth(n).map_or(b.len(), |(i, _)| i)];
            let a_suffix = if n < a_chars.len() {
                &a[a.char_indices().nth(n).map_or(a.len(), |(i, _)| i)..]
            } else {
                ""
            };
            let b_suffix = &b[b.char_indices().nth(n).map_or(b.len(), |(i, _)| i)..];
            return Ok(format!(
                "{}{}",
                prefix,
                midpoint(a_suffix, Some(b_suffix), digits)?
            ));
        }
    }

    // first digits (or lack of digit) are different
    let digit_a = if a.is_empty() {
        0
    } else {
        digits
            .find(a.chars().next().unwrap())
            .ok_or(LateriteError {
                message: "invalid digit".to_string(),
                error: "invalid-order".to_string(),
            })?
    };
    let digit_b = match b {
        Some(b) => digits
            .find(b.chars().next().unwrap())
            .ok_or(LateriteError {
                message: "invalid digit".to_string(),
                error: "invalid-order".to_string(),
            })?,
        None => digits.len(),
    };

    if digit_b - digit_a > 1 {
        let mid_digit = ((digit_a + digit_b) as f64 * 0.5).round() as usize;
        return Ok(digits.chars().nth(mid_digit).unwrap().to_string());
    } else {
        // first digits are consecutive
        if let Some(b) = b {
            if b.len() > 1 {
                return Ok(b.chars().next().unwrap().to_string());
            }
        }
        // `b` is null or has length 1 (a single digit).
        // the first digit of `a` is the previous digit to `b`,
        // or 9 if `b` is null.
        // given, for example, midpoint('49', '5'), return
        // '4' + midpoint('9', null), which will become
        // '4' + '9' + midpoint('', null), which is '495'
        let first = digits.chars().nth(digit_a).unwrap();
        let rest = if a.is_empty() {
            ""
        } else {
            &a[a.char_indices().nth(1).map_or(a.len(), |(i, _)| i)..]
        };
        return Ok(format!("{}{}", first, midpoint(rest, None, digits)?));
    }
}

fn validate_integer(int: &str) -> Result<(), LateriteError> {
    if int.len() != get_integer_length(int.chars().next().unwrap())? {
        return Err(LateriteError {
            message: format!("invalid integer part of order key: {}", int),
            error: "invalid-order".to_string(),
        });
    }
    Ok(())
}

fn get_integer_length(head: char) -> Result<usize, LateriteError> {
    if head >= 'a' && head <= 'z' {
        Ok((head as usize) - ('a' as usize) + 2)
    } else if head >= 'A' && head <= 'Z' {
        Ok(('Z' as usize) - (head as usize) + 2)
    } else {
        Err(LateriteError {
            message: format!("invalid order key head: {}", head),
            error: "invalid-order".to_string(),
        })
    }
}

fn get_integer_part(key: &str) -> Result<&str, LateriteError> {
    let integer_part_length = get_integer_length(key.chars().next().ok_or(LateriteError {
        message: "empty key".to_string(),
        error: "invalid-order".to_string(),
    })?)?;
    if integer_part_length > key.len() {
        return Err(LateriteError {
            message: format!("invalid order key: {}", key),
            error: "invalid-order".to_string(),
        });
    }
    Ok(&key[..integer_part_length])
}

fn validate_order_key(key: &str, digits: &str) -> Result<(), LateriteError> {
    let zero = digits.chars().next().unwrap();
    if key == format!("A{}", zero.to_string().repeat(26)) {
        return Err(LateriteError {
            message: format!("invalid order key: {}", key),
            error: "invalid-order".to_string(),
        });
    }
    // getIntegerPart will throw if the first character is bad,
    // or the key is too short.  we'd call it to check these things
    // even if we didn't need the result
    let i = get_integer_part(key)?;
    let f = &key[i.len()..];
    if f.ends_with(zero) {
        return Err(LateriteError {
            message: format!("invalid order key: {}", key),
            error: "invalid-order".to_string(),
        });
    }
    Ok(())
}

// note that this may return null, as there is a largest integer
fn increment_integer(x: &str, digits: &str) -> Result<Option<String>, LateriteError> {
    validate_integer(x)?;
    let chars: Vec<char> = x.chars().collect();
    let head = chars[0];
    let mut digs = chars[1..].to_vec();
    let mut carry = true;
    for i in (0..digs.len()).rev() {
        if !carry {
            break;
        }
        let d = digits.find(digs[i]).ok_or(LateriteError {
            message: "invalid digit".to_string(),
            error: "invalid-order".to_string(),
        })? + 1;
        if d == digits.len() {
            digs[i] = digits.chars().next().unwrap();
        } else {
            digs[i] = digits.chars().nth(d).unwrap();
            carry = false;
        }
    }
    if carry {
        if head == 'Z' {
            return Ok(Some(format!("a{}", digits.chars().next().unwrap())));
        }
        if head == 'z' {
            return Ok(None);
        }
        let h = char::from_u32(head as u32 + 1).unwrap();
        if h > 'a' {
            digs.push(digits.chars().next().unwrap());
        } else {
            digs.pop();
        }
        Ok(Some(format!("{}{}", h, digs.iter().collect::<String>())))
    } else {
        Ok(Some(format!("{}{}", head, digs.iter().collect::<String>())))
    }
}

// note that this may return null, as there is a smallest integer
fn decrement_integer(x: &str, digits: &str) -> Result<Option<String>, LateriteError> {
    validate_integer(x)?;
    let chars: Vec<char> = x.chars().collect();
    let head = chars[0];
    let mut digs = chars[1..].to_vec();
    let mut borrow = true;
    for i in (0..digs.len()).rev() {
        if !borrow {
            break;
        }
        let d = digits.find(digs[i]).ok_or(LateriteError {
            message: "invalid digit".to_string(),
            error: "invalid-order".to_string(),
        })? as isize
            - 1;
        if d == -1 {
            digs[i] = digits.chars().last().unwrap();
        } else {
            digs[i] = digits.chars().nth(d as usize).unwrap();
            borrow = false;
        }
    }
    if borrow {
        if head == 'a' {
            return Ok(Some(format!("Z{}", digits.chars().last().unwrap())));
        }
        if head == 'A' {
            return Ok(None);
        }
        let h = char::from_u32(head as u32 - 1).unwrap();
        if h < 'Z' {
            digs.push(digits.chars().last().unwrap());
        } else {
            digs.pop();
        }
        Ok(Some(format!("{}{}", h, digs.iter().collect::<String>())))
    } else {
        Ok(Some(format!("{}{}", head, digs.iter().collect::<String>())))
    }
}

// `a` is an order key or null (START).
// `b` is an order key or null (END).
// `a < b` lexicographically if both are non-null.
// digits is a string such as '0123456789' for base 10.  Digits must be in
// ascending character code order!
pub fn generate_key_between(a: Option<&str>, b: Option<&str>) -> Result<String, LateriteError> {
    if let Some(a) = a {
        validate_order_key(a, DIGITS)?;
    }
    if let Some(b) = b {
        validate_order_key(b, DIGITS)?;
    }
    if let (Some(a), Some(b)) = (a, b) {
        if a >= b {
            return Err(LateriteError {
                message: format!("{} >= {}", a, b),
                error: "invalid-order".to_string(),
            });
        }
    }

    match (a, b) {
        (None, None) => Ok(format!("a{}", DIGITS.chars().next().unwrap())),
        (None, Some(b)) => {
            let ib = get_integer_part(b)?;
            let fb = &b[ib.len()..];
            let zero = DIGITS.chars().next().unwrap();
            if ib == format!("A{}", zero.to_string().repeat(26)) {
                return Ok(format!("{}{}", ib, midpoint("", Some(fb), DIGITS)?));
            }
            if ib < b {
                return Ok(ib.to_string());
            }
            let res = decrement_integer(ib, DIGITS)?;
            res.ok_or_else(|| LateriteError {
                message: "cannot decrement any more".to_string(),
                error: "invalid-order".to_string(),
            })
        }
        (Some(a), None) => {
            let ia = get_integer_part(a)?;
            let fa = &a[ia.len()..];
            let i = increment_integer(ia, DIGITS)?;
            match i {
                None => Ok(format!("{}{}", ia, midpoint(fa, None, DIGITS)?)),
                Some(i) => Ok(i),
            }
        }
        (Some(a), Some(b)) => {
            let ia = get_integer_part(a)?;
            let fa = &a[ia.len()..];
            let ib = get_integer_part(b)?;
            let fb = &b[ib.len()..];
            if ia == ib {
                return Ok(format!("{}{}", ia, midpoint(fa, Some(fb), DIGITS)?));
            }
            let i = increment_integer(ia, DIGITS)?;
            let i = i.ok_or_else(|| LateriteError {
                message: "cannot increment any more".to_string(),
                error: "invalid-order".to_string(),
            })?;
            if i.as_str() < b {
                return Ok(i);
            }
            Ok(format!("{}{}", ia, midpoint(fa, None, DIGITS)?))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(a: Option<&str>, b: Option<&str>, exp: &str) {
        let act = generate_key_between(a, b).unwrap_or_else(|e| e.message);
        assert_eq!(exp, act, "{} == {}", exp, act);
    }

    #[test]
    fn test_generate_key_between() {
        check(None, None, "a0");
        check(None, Some("a0"), "Zz");
        check(None, Some("Zz"), "Zy");
        check(Some("a0"), None, "a1");
        check(Some("a1"), None, "a2");
        check(Some("a0"), Some("a1"), "a0V");
        check(Some("a1"), Some("a2"), "a1V");
        check(Some("a0V"), Some("a1"), "a0l");
        check(Some("Zz"), Some("a0"), "ZzV");
        check(Some("Zz"), Some("a1"), "a0");
        check(None, Some("Y00"), "Xzzz");
        check(Some("bzz"), None, "c000");
        check(Some("a0"), Some("a0V"), "a0G");
        check(Some("a0"), Some("a0G"), "a08");
        check(Some("b125"), Some("b129"), "b127");
        check(Some("a0"), Some("a1V"), "a1");
        check(Some("Zz"), Some("a01"), "a0");
        check(None, Some("a0V"), "a0");
        check(None, Some("b999"), "b99");
        check(
            None,
            Some("A00000000000000000000000000"),
            "invalid order key: A00000000000000000000000000",
        );
        check(
            None,
            Some("A000000000000000000000000001"),
            "A000000000000000000000000000V",
        );
        check(
            Some("zzzzzzzzzzzzzzzzzzzzzzzzzzy"),
            None,
            "zzzzzzzzzzzzzzzzzzzzzzzzzzz",
        );
        check(
            Some("zzzzzzzzzzzzzzzzzzzzzzzzzzz"),
            None,
            "zzzzzzzzzzzzzzzzzzzzzzzzzzzV",
        );
        check(Some("a00"), None, "invalid order key: a00");
        check(Some("a00"), Some("a1"), "invalid order key: a00");
        check(Some("0"), Some("1"), "invalid order key head: 0");
        check(Some("a1"), Some("a0"), "a1 >= a0");
    }
}
