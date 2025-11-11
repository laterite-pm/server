// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

/// A trait for converting values into `Option<T>`.
///
/// This trait allows functions to accept either a value of type `T` or an `Option<T>`,
/// providing a unified interface for handling optional values.
///
/// # Examples
///
/// ```
/// use crate::utils::option::ToOptional;
///
/// // Convert a value to Some(value)
/// let value = 42;
/// assert_eq!(value.into_option(), Some(42));
///
/// // Option<T> remains unchanged
/// let opt: Option<i32> = Some(42);
/// assert_eq!(opt.into_option(), Some(42));
///
/// let opt: Option<i32> = None;
/// assert_eq!(opt.into_option(), None);
/// ```
pub trait ToOptional<T> {
    /// Converts the value into an `Option<T>`.
    ///
    /// - For values of type `T`, wraps them in `Some(T)`.
    /// - For values of type `Option<T>`, returns them unchanged.
    fn into_option(self) -> Option<T>;
}

impl<T> ToOptional<T> for T {
    fn into_option(self) -> Option<T> {
        Some(self)
    }
}

impl<T> ToOptional<T> for Option<T> {
    fn into_option(self) -> Option<T> {
        self
    }
}
