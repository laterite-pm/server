// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

// This is based on https://github.com/rocicorp/fractional-indexing which itself is based
// on https://observablehq.com/@dgreensp/implementing-fractional-indexing

use crate::utils::error::LateriteError;

pub const DIGITS: &str = "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";

// The order key columns are VARCHAR(50).
pub const MAX_ORDER_KEY_LENGTH: usize = 50;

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

        Ok(digits.chars().nth(mid_digit).unwrap().to_string())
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

        Ok(format!("{}{}", first, midpoint(rest, None, digits)?))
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

pub fn validate_order_key(key: &str) -> Result<(), LateriteError> {
    // Also keeps the slicing below on character boundaries: every digit is ASCII.
    if key.len() > MAX_ORDER_KEY_LENGTH || !key.chars().all(|c| DIGITS.contains(c)) {
        return Err(LateriteError {
            message: format!("invalid order key: {}", key),
            error: "invalid-order".to_string(),
        });
    }

    let zero = DIGITS.chars().next().unwrap();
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

/// Fails with `order-key-too-long` when the only keys left between `a` and `b`
/// are longer than [`MAX_ORDER_KEY_LENGTH`].
pub fn generate_key_between(a: Option<&str>, b: Option<&str>) -> Result<String, LateriteError> {
    let key = unbounded_key_between(a, b)?;

    if key.len() > MAX_ORDER_KEY_LENGTH {
        return Err(LateriteError {
            message: "No room left between these order keys".to_string(),
            error: "order-key-too-long".to_string(),
        });
    }

    Ok(key)
}

// `a` is an order key or null (START).
// `b` is an order key or null (END).
// Reversed bounds are swapped, equal bounds are rejected.
// digits is a string such as '0123456789' for base 10.  Digits must be in
// ascending character code order!
fn unbounded_key_between(a: Option<&str>, b: Option<&str>) -> Result<String, LateriteError> {
    if let Some(a) = a {
        validate_order_key(a)?;
    }

    if let Some(b) = b {
        validate_order_key(b)?;
    }

    // The key sits between two bounds whichever way round they are.
    let (a, b) = match (a, b) {
        (Some(a), Some(b)) if a > b => (Some(b), Some(a)),
        _ => (a, b),
    };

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

    /// Panics unless the key sorts strictly between `a` and `b`, whichever way
    /// round they are.
    fn key_between(a: Option<&str>, b: Option<&str>) -> String {
        let key =
            generate_key_between(a, b).unwrap_or_else(|e| panic!("{a:?} .. {b:?}: {}", e.message));

        let (lower, upper) = match (a, b) {
            (Some(a), Some(b)) if a > b => (Some(b), Some(a)),
            _ => (a, b),
        };

        assert!(
            lower.is_none_or(|lower| lower < key.as_str())
                && upper.is_none_or(|upper| key.as_str() < upper),
            "{a:?} .. {b:?}: {key} is not between them"
        );
        assert!(
            validate_order_key(&key).is_ok(),
            "{a:?} .. {b:?}: {key} is not a valid key"
        );

        key
    }

    fn random(seed: &mut u64) -> f64 {
        *seed = (*seed * 1103515245 + 12345) & 0x7fffffff;
        *seed as f64 / 2147483648.0
    }

    #[test]
    fn matches_the_upstream_reference_cases() {
        let cases = [
            (None, None, "a0"),
            (None, Some("a0"), "Zz"),
            (None, Some("Zz"), "Zy"),
            (Some("a0"), None, "a1"),
            (Some("a1"), None, "a2"),
            (Some("a0"), Some("a1"), "a0V"),
            (Some("a1"), Some("a2"), "a1V"),
            (Some("a0V"), Some("a1"), "a0l"),
            (Some("Zz"), Some("a0"), "ZzV"),
            (Some("Zz"), Some("a1"), "a0"),
            (None, Some("Y00"), "Xzzz"),
            (Some("bzz"), None, "c000"),
            (Some("a0"), Some("a0V"), "a0G"),
            (Some("a0"), Some("a0G"), "a08"),
            (Some("b125"), Some("b129"), "b127"),
            (Some("a0"), Some("a1V"), "a1"),
            (Some("Zz"), Some("a01"), "a0"),
            (None, Some("a0V"), "a0"),
            (None, Some("b999"), "b99"),
            (
                None,
                Some("A000000000000000000000000001"),
                "A000000000000000000000000000V",
            ),
            (
                Some("zzzzzzzzzzzzzzzzzzzzzzzzzzy"),
                None,
                "zzzzzzzzzzzzzzzzzzzzzzzzzzz",
            ),
            (
                Some("zzzzzzzzzzzzzzzzzzzzzzzzzzz"),
                None,
                "zzzzzzzzzzzzzzzzzzzzzzzzzzzV",
            ),
            (Some("a1"), Some("a0"), "a0V"),
        ];

        for (a, b, expected) in cases {
            assert_eq!(key_between(a, b), expected, "{a:?} .. {b:?}");
        }
    }

    #[test]
    fn a_key_sorts_strictly_between_any_two_valid_keys() {
        let keys = [
            "A000000000000000000000000001",
            "Xzzz",
            "Y00",
            "Zz",
            "a0",
            "a01",
            "a08",
            "a0G",
            "a0V",
            "a0l",
            "a1",
            "a1V",
            "azz",
            "b00",
            "b125",
            "b127",
            "b129",
            "b99",
            "b999",
            "zzzzzzzzzzzzzzzzzzzzzzzzzzz",
        ];

        for (i, &a) in keys.iter().enumerate() {
            key_between(None, Some(a));
            key_between(Some(a), None);

            for &b in &keys[i + 1..] {
                key_between(Some(a), Some(b));
                key_between(Some(b), Some(a));
            }
        }
    }

    #[test]
    fn inserts_at_one_spot_stay_ordered_until_the_keys_run_out_of_room() {
        let mut next = "a1".to_string();
        let mut inserts = 0;

        // A key gains a character every 6 inserts at one spot.
        let error = loop {
            if let Err(error) = generate_key_between(Some("a0"), Some(&next)) {
                break error;
            }

            next = key_between(Some("a0"), Some(&next));
            inserts += 1;
        };

        assert_eq!(error.error, "order-key-too-long");
        assert_eq!(next.len(), MAX_ORDER_KEY_LENGTH);
        assert_eq!(inserts, 288);
    }

    #[test]
    fn a_thousand_inserts_at_random_positions_stay_ordered() {
        let mut seed = 1;
        let mut keys: Vec<String> = Vec::new();

        for _ in 0..1000 {
            let position = (random(&mut seed) * (keys.len() + 1) as f64) as usize;
            let key = key_between(
                position
                    .checked_sub(1)
                    .and_then(|i| keys.get(i).map(String::as_str)),
                keys.get(position).map(String::as_str),
            );
            keys.insert(position, key);
        }
    }

    #[test]
    fn rejects_invalid_order_keys() {
        let invalid = [
            // trailing zero
            (Some("a00"), None),
            (Some("a00"), Some("a1")),
            // the smallest integer part
            (None, Some("A00000000000000000000000000")),
            // head outside A-Z and a-z
            (Some("0"), Some("1")),
            // too short for its head
            (Some("a"), None),
            (Some(""), None),
            // characters outside the alphabet
            (Some("aé"), None),
            (Some("a0é"), None),
            (None, Some("a-1")),
            (Some("a0"), Some("a0 ")),
            // longer than the column
            (Some("a0111111111111111111111111111111111111111111111111V"), None),
            // equal bounds; reversed bounds are swapped
            (Some("a0"), Some("a0")),
        ];

        for (a, b) in invalid {
            let Err(error) = generate_key_between(a, b) else {
                panic!("{a:?} .. {b:?} produced a key");
            };

            assert_eq!(error.error, "invalid-order", "{a:?} .. {b:?}");
        }
    }
}
