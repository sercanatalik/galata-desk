//! A market as an order is checked against it: how finely a size and a
//! price in it can be written. galata-markets states the size step in the
//! instrument's reference (`markets::hand::asset`).

/// A market, as an order's size and price are checked against it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Asset {
    /// Kept for the venue's own numbering; an order through galata-markets
    /// names its ticker instead, and leaves it 0.
    pub number: u32,
    /// Decimal places a size may have.
    pub sz_decimals: u32,
    pub spot: bool,
}

impl Asset {
    /// Decimal places a price may have. The venue allows six in all for a
    /// perpetual and eight for spot, shared between price and size.
    pub fn price_decimals(&self) -> u32 {
        let total = if self.spot { 8 } else { 6 };
        total - self.sz_decimals.min(total)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_price_has_what_the_size_leaves_of_six_places_or_eight_for_spot() {
        let perp = Asset {
            number: 0,
            sz_decimals: 2,
            spot: false,
        };
        assert_eq!(perp.price_decimals(), 4);
        let spot = Asset {
            number: 0,
            sz_decimals: 2,
            spot: true,
        };
        assert_eq!(spot.price_decimals(), 6);
    }
}
