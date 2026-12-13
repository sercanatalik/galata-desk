//! What a market is, in words, as far as the desk knows it without asking a
//! venue: a main dex market is crypto, and a deployer's documentation is
//! linked by hand. galata-markets does not serve the venue's annotations.

#[derive(Debug, Clone, PartialEq, Default)]
pub struct About {
    /// The company the market references: `Anthropic, PBC`. `None` for a
    /// commodity, an index, or a description in a form not recognised.
    pub name: Option<String>,
    /// Where the referenced security trades: `Nasdaq: NVDA`. For a market
    /// not yet listed, where it is expected to: `Nasdaq: ANT (expected)`.
    pub listing: Option<String>,
    /// `Stock`, `Pre-IPO`, `Commodity`, `Index`, `Crypto`, or the venue's
    /// own word for a kind this build does not know.
    pub category: Option<String>,
    /// The name the venue's app shows, when it differs from the ticker.
    pub display_name: Option<String>,
    /// The venue's description, whole.
    pub description: Option<String>,
}

impl About {
    /// A main-dex market: the venue says nothing about it, but every one of
    /// them is a crypto asset.
    pub fn main_dex() -> Self {
        About {
            category: Some("Crypto".into()),
            ..About::default()
        }
    }

    /// The name, or failing that the category: what fits on a tile.
    pub fn headline(&self) -> Option<&str> {
        self.name.as_deref().or(self.category.as_deref())
    }
}

/// A page of a deployer's documentation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocLink {
    pub label: &'static str,
    pub url: &'static str,
}

const fn link(label: &'static str, url: &'static str) -> DocLink {
    DocLink { label, url }
}

/// Where a market's deployer explains it: its specification and how its
/// oracle price is made. The venue does not say, so this is kept by hand;
/// a dex not listed here has no links. `pre_ipo` picks the pre-IPO
/// specifications where a deployer keeps them apart.
pub fn docs(dex: &str, pre_ipo: bool) -> Vec<DocLink> {
    match dex {
        "" => vec![link(
            "Hyperliquid oracle",
            "https://hyperliquid.gitbook.io/hyperliquid-docs/hypercore/oracle",
        )],
        "xyz" => vec![
            if pre_ipo {
                link(
                    "Pre-IPO specifications",
                    "https://docs.trade.xyz/perpetuals/specifications-and-schedules/pre-ipo-specification-index",
                )
            } else {
                link(
                    "Specifications",
                    "https://docs.trade.xyz/perpetuals/specifications-and-schedules/specification-index",
                )
            },
            link(
                "Oracle price",
                "https://docs.trade.xyz/perpetuals/mechanics/oracle-price",
            ),
            link("trade[XYZ] docs", "https://docs.trade.xyz"),
        ],
        "flx" => vec![link("Felix perps docs", "https://usefelix.gitbook.io/perps")],
        _ => vec![],
    }
    .into_iter()
    .chain((!dex.is_empty()).then(|| {
        link(
            "Builder-deployed perps (HIP-3)",
            "https://hyperliquid.gitbook.io/hyperliquid-docs/hyperliquid-improvement-proposals-hips/hip-3-builder-deployed-perpetuals",
        )
    }))
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_dex_links_its_own_docs_and_builder_dexes_link_hip3() {
        let xyz = docs("xyz", true);
        assert_eq!(xyz[0].label, "Pre-IPO specifications");
        assert!(xyz.iter().any(|l| l.label == "Oracle price"));
        assert_eq!(docs("xyz", false)[0].label, "Specifications");
        assert_eq!(docs("", false).len(), 1);
        // A dex with no docs known still links what HIP-3 is.
        let unknown = docs("io", false);
        assert_eq!(unknown.len(), 1);
        assert!(unknown[0].url.contains("hip-3"));
    }
}
