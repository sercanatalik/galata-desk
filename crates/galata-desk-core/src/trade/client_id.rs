//! **An order's client id**: the id the desk gives every order it sends
//! through galata-markets, from which galata-markets derives the venue's
//! client id.

/// **An order's client id**, Hyperliquid's `cloid`: sixteen random bytes,
/// sent as `0x` and 32 hex digits, so the order can be found by it whatever
/// the venue answers (`attribute-real-accounts`, `order-actions`). A new one
/// for every order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ClientId([u8; 16]);

impl ClientId {
    /// A new id, from the operating system's randomness.
    pub fn fresh() -> Self {
        let mut bytes = [0u8; 16];
        getrandom::fill(&mut bytes).expect("the operating system provides randomness");
        Self(bytes)
    }

    /// An id of these bytes: a test's, to compare orders by.
    pub const fn from_bytes(bytes: [u8; 16]) -> Self {
        Self(bytes)
    }

    /// As the venue takes it: `0x` and 32 lower-case hex digits.
    pub fn hex(&self) -> String {
        let mut out = String::from("0x");
        for b in self.0 {
            out.push_str(&format!("{b:02x}"));
        }
        out
    }
}
