#[derive(Debug)]
pub enum OrderError {
    MissingField,
    BadQuantity(String),
}

pub struct Order {
    pub sku: String,
    pub quantity: u32,
}

pub fn parse_order(line: &str) -> Result<Order, OrderError> {
    let (sku, qty) = line.split_once(';').ok_or(OrderError::MissingField)?;
    let quantity = qty
        .trim()
        .parse()
        .map_err(|_| OrderError::BadQuantity(qty.to_string()))?;
    Ok(Order {
        sku: sku.to_string(),
        quantity,
    })
}
