// SPDX-FileCopyrightText: 2026 Wibo Kuipers
// SPDX-License-Identifier: AGPL-3.0-only

use laterite_macros::optional_fields;
use serde::Serialize;
use sqlx::FromRow;

mod create;
mod delete;
mod set_order;

pub use create::{create_pin, CreatePinData};
pub use delete::delete_pin;
pub use set_order::{set_pin_order, SetPinOrderData};

#[optional_fields]
#[derive(Serialize, FromRow)]
pub struct Pin {
    pin_id: Option<i32>,
    pin_type: Option<String>,
    pin_associated_id: Option<String>,
    pin_order_key: Option<String>,

    project_name: Option<String>,
    project_color: Option<String>,
    project_icon: Option<String>,
}
