//! Döviz, altın, kripto ve borsa fiyatları. Yalnızca bilgi amaçlıdır, fiyatlar
//! gecikmeli olabilir. İnternete yalnızca sorulan simgenin adı gider.

use serde::Deserialize;

use crate::lang::tr;
use crate::http;

/// Bir ons kaç gram.
const OUNCE: f64 = 31.103_476_8;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Asset {
    Dollar,
    Euro,
    Sterling,
    /// Gram altın, lira.
    Gold,
    Bitcoin,
    Ethereum,
    Bist,
    Stock(String),
}

impl Asset {
    pub const MARKET: [Asset; 7] =
        [Asset::Dollar, Asset::Euro, Asset::Sterling, Asset::Gold, Asset::Bitcoin, Asset::Ethereum, Asset::Bist];

    pub fn name(&self) -> String {
        match self {
            Asset::Dollar => tr("Dolar").into(),
            Asset::Euro => "Euro".into(),
            Asset::Sterling => tr("Sterlin").into(),
            Asset::Gold => tr("Gram altın").into(),
            Asset::Bitcoin => "Bitcoin".into(),
            Asset::Ethereum => "Ethereum".into(),
            Asset::Bist => "BIST 100".into(),
            Asset::Stock(symbol) => symbol.trim_end_matches(".IS").into(),
        }
    }

    /// Bardaki kısa adı.
    pub fn short(&self) -> String {
        match self {
            Asset::Dollar => "USD".into(),
            Asset::Euro => "EUR".into(),
            Asset::Sterling => "GBP".into(),
            Asset::Gold => tr("ALTIN").into(),
            Asset::Bitcoin => "BTC".into(),
            Asset::Ethereum => "ETH".into(),
            Asset::Bist => "BIST".into(),
            Asset::Stock(_) => self.name(),
        }
    }

    fn symbol(&self) -> &str {
        match self {
            Asset::Dollar => "TRY=X",
            Asset::Euro => "EURTRY=X",
            Asset::Sterling => "GBPTRY=X",
            Asset::Gold => "GC=F",
            Asset::Bitcoin => "BTC-USD",
            Asset::Ethereum => "ETH-USD",
            Asset::Bist => "XU100.IS",
            Asset::Stock(symbol) => symbol,
        }
    }

    pub fn format(&self, price: f64) -> String {
        match self {
            Asset::Dollar | Asset::Euro | Asset::Sterling => format!("{} ₺", number(price, 2)),
            Asset::Gold => format!("{} ₺", number(price, 0)),
            Asset::Bitcoin | Asset::Ethereum => format!("{} $", number(price, 0)),
            Asset::Bist => number(price, 0),
            Asset::Stock(symbol) if symbol.ends_with(".IS") => format!("{} ₺", number(price, 2)),
            Asset::Stock(_) => format!("{} $", number(price, 2)),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Range {
    #[default]
    Day,
    Week,
    Month,
    Year,
}

impl Range {
    pub const ALL: [Range; 4] = [Range::Day, Range::Week, Range::Month, Range::Year];

    pub fn name(self) -> &'static str {
        [tr("Gün"), tr("Hafta"), tr("Ay"), tr("Yıl")][self as usize]
    }

    fn query(self) -> &'static str {
        ["range=1d&interval=15m", "range=5d&interval=1h", "range=1mo&interval=1d", "range=1y&interval=1wk"][self as usize]
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Quote {
    pub price: f64,
    /// Aralığın başına göre yüzde.
    pub change: f64,
    pub points: Vec<f64>,
}

/// Bekletir, ayrı iş parçacığından çağrılmalı.
pub fn fetch(asset: &Asset, range: Range) -> Result<Quote, String> {
    let read = |symbol: &str| {
        let path = format!("/v8/finance/chart/{}?{}", symbol.replace('=', "%3D"), range.query());
        http::get("query1.finance.yahoo.com", &path).and_then(|body| parse(&body))
    };
    let mut quote = read(asset.symbol())?;
    if asset.symbol().ends_with("=X") {
        smooth(&mut quote.points);
    }
    if *asset != Asset::Gold {
        return Ok(quote);
    }
    // Ons dolarla satılır; gramı güncel dolar kuruyla liraya çevrilir.
    let rate = read(Asset::Dollar.symbol())?.price / OUNCE;
    Ok(Quote { price: quote.price * rate, change: quote.change, points: quote.points.iter().map(|p| p * rate).collect() })
}

/// Kur akışında arada bir tek ölçümlük yanlış fiyat gelir ve grafikte uçurum
/// gibi durur. İki yanı birbirini tutan böyle bir nokta komşularına uydurulur.
fn smooth(points: &mut [f64]) {
    for i in 1..points.len().saturating_sub(1) {
        let (before, after) = (points[i - 1], points[i + 1]);
        let middle = (before + after) / 2.0;
        let away = (points[i] - middle).abs();
        if away > middle * 0.0005 && away > 5.0 * (before - after).abs() {
            points[i] = middle;
        }
    }
}

fn parse(body: &str) -> Result<Quote, String> {
    #[derive(Deserialize)]
    struct Answer {
        chart: Chart,
    }
    #[derive(Deserialize)]
    struct Chart {
        result: Option<Vec<Series>>,
    }
    #[derive(Deserialize)]
    struct Series {
        meta: Meta,
        #[serde(default)]
        indicators: Option<Indicators>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Meta {
        regular_market_price: f64,
        chart_previous_close: Option<f64>,
    }
    #[derive(Deserialize)]
    struct Indicators {
        quote: Vec<Prices>,
    }
    #[derive(Deserialize)]
    struct Prices {
        #[serde(default)]
        close: Vec<Option<f64>>,
    }
    let answer: Answer = serde_json::from_str(body).map_err(|e| e.to_string())?;
    let series = answer.chart.result.into_iter().flatten().next().ok_or(tr("fiyat bulunamadı"))?;
    let price = series.meta.regular_market_price;
    let points: Vec<f64> = series
        .indicators
        .and_then(|i| i.quote.into_iter().next())
        .map(|q| q.close.into_iter().flatten().collect())
        .unwrap_or_default();
    let before = series.meta.chart_previous_close.or(points.first().copied()).filter(|p| *p > 0.0).unwrap_or(price);
    Ok(Quote { price, change: (price / before - 1.0) * 100.0, points })
}

/// 1234567.8 → "1.234.567,80".
pub fn number(value: f64, digits: usize) -> String {
    let text = format!("{:.digits$}", value.abs());
    let (whole, part) = text.split_once('.').map_or((text.as_str(), None), |(w, p)| (w, Some(p)));
    let english = crate::lang::english();
    let mut grouped = String::new();
    for (i, c) in whole.chars().enumerate() {
        if i > 0 && (whole.len() - i).is_multiple_of(3) {
            grouped.push(if english { ',' } else { '.' });
        }
        grouped.push(c);
    }
    let sign = if value < 0.0 { "-" } else { "" };
    match part {
        Some(part) if english => format!("{sign}{grouped}.{part}"),
        Some(part) => format!("{sign}{grouped},{part}"),
        None => format!("{sign}{grouped}"),
    }
}

pub fn percent(change: f64) -> String {
    let sign = if change >= 0.005 { "+" } else { "" };
    if crate::lang::english() {
        return format!("{sign}{}%", number(change, 2));
    }
    format!("{sign}%{}", number(change, 2)).replace("%-", "-%")
}

/// Fiyat çizgisinin SVG yolu ve altını dolduran kapalı yol.
pub fn chart(points: &[f64], width: f64, height: f64) -> (String, String) {
    if points.len() < 2 {
        return Default::default();
    }
    let (low, high) = points.iter().fold((f64::MAX, f64::MIN), |(l, h), p| (l.min(*p), h.max(*p)));
    let span = if high > low { high - low } else { 1.0 };
    // Çizgi kalınlığı kenarda kesilmesin.
    let margin = height * 0.06;
    let line: Vec<String> = points
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let x = i as f64 / (points.len() - 1) as f64 * width;
            let y = height - margin - (p - low) / span * (height - 2.0 * margin);
            format!("{x:.1} {y:.1}")
        })
        .collect();
    let line = format!("M {}", line.join(" L "));
    let fill = format!("{line} L {width:.1} {height:.1} L 0 {height:.1} Z");
    (line, fill)
}

/// "1.250,5", "1250.5" ve "1250,5" yazımlarını okur.
pub fn amount(text: &str) -> Option<f64> {
    let text: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    crate::calculator::number(&text).filter(|v| v.is_finite() && *v >= 0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_written_the_turkish_way() {
        assert_eq!(number(1_234_567.8, 2), "1.234.567,80");
        assert_eq!(number(42.0, 0), "42");
        assert_eq!(number(-999.995, 1), "-1.000,0");
        assert_eq!((percent(1.234), percent(-0.5), percent(0.0)), ("+%1,23".into(), "-%0,50".into(), "%0,00".into()));
    }

    #[test]
    fn amounts_are_read_in_both_notations() {
        assert_eq!(amount("1.250,5"), Some(1250.5));
        assert_eq!(amount("1250.5"), Some(1250.5));
        assert_eq!((amount("1.000"), amount("1.000.000"), amount("0.125")), (Some(1000.0), Some(1_000_000.0), Some(0.125)));
        assert_eq!((amount("abc"), amount("-3"), amount("")), (None, None, None));
    }

    #[test]
    fn quote_is_read_and_gaps_are_skipped() {
        let body = r#"{"chart":{"result":[{"meta":{"regularMarketPrice":110.0,"chartPreviousClose":100.0},
            "indicators":{"quote":[{"close":[100.0,null,105.0]}]}}],"error":null}}"#;
        let quote = parse(body).unwrap();
        assert_eq!(quote.points, [100.0, 105.0]);
        assert!((quote.change - 10.0).abs() < 1e-9);
        assert!(parse(r#"{"chart":{"result":null}}"#).is_err());
    }

    #[test]
    fn a_single_wrong_price_does_not_make_a_cliff() {
        let mut points = [51.611, 51.608, 51.4559, 51.6106, 51.6085];
        smooth(&mut points);
        assert!(points.iter().all(|p| *p > 51.6));
        let real = [50.0, 50.0, 50.5, 51.0, 51.0, 50.4];
        let mut kept = real;
        smooth(&mut kept);
        assert_eq!(kept, real);
    }

    #[test]
    fn chart_stays_inside_its_box() {
        let (line, fill) = chart(&[1.0, 3.0, 2.0], 100.0, 40.0);
        assert_eq!(line, "M 0.0 37.6 L 50.0 2.4 L 100.0 20.0");
        assert!(fill.ends_with("L 100.0 40.0 L 0 40.0 Z"));
        assert_eq!(chart(&[1.0], 100.0, 40.0).0, "");
    }
}
