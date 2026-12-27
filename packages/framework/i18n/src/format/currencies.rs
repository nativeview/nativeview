//! Complete active ISO-4217 currency metadata table (~170 currencies) with
//! alphabetic code, numeric code, standard minor-unit exponent (`0`, `2`, `3`, `4`),
//! display symbol, and English name.

/// Metadata for one active ISO-4217 currency.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CurrencyInfo {
    /// Uppercase 3-letter ISO-4217 code (e.g. `"USD"`, `"EUR"`, `"JPY"`, `"KWD"`).
    pub code: &'static str,
    /// ISO-4217 numeric code (e.g. `840` for USD, `978` for EUR).
    pub numeric: u16,
    /// Number of fractional minor-unit digits (`0` for JPY/KRW/VND, `2` for USD/EUR, `3` for KWD/BHD, `4` for CLF/UYW).
    pub minor_units: u8,
    /// Preferred narrow/common display symbol (falls back to ISO code when no distinct symbol exists).
    pub symbol: &'static str,
    /// English ISO-4217 currency name.
    pub name: &'static str,
}

macro_rules! cur {
    ($code:literal, $num:literal, $minor:literal, $sym:literal, $name:literal) => {
        CurrencyInfo {
            code: $code,
            numeric: $num,
            minor_units: $minor,
            symbol: $sym,
            name: $name,
        }
    };
}

/// Complete sorted table of active ISO-4217 currencies (sorted lexicographically by `code`
/// for O(log N) binary search).
pub const ISO_4217_CURRENCIES: &[CurrencyInfo] = &[
    cur!("AED", 784, 2, "AED", "UAE Dirham"),
    cur!("AFN", 971, 2, "؋", "Afghani"),
    cur!("ALL", 8, 2, "L", "Lek"),
    cur!("AMD", 51, 2, "֏", "Armenian Dram"),
    cur!("ANG", 532, 2, "ƒ", "Netherlands Antillean Guilder"),
    cur!("AOA", 973, 2, "Kz", "Kwanza"),
    cur!("ARS", 32, 2, "ARS", "Argentine Peso"),
    cur!("AUD", 36, 2, "A$", "Australian Dollar"),
    cur!("AWG", 533, 2, "ƒ", "Aruban Florin"),
    cur!("AZN", 944, 2, "₼", "Azerbaijan Manat"),
    cur!("BAM", 977, 2, "KM", "Convertible Mark"),
    cur!("BBD", 52, 2, "Bds$", "Barbados Dollar"),
    cur!("BDT", 50, 2, "৳", "Taka"),
    cur!("BGN", 975, 2, "лв", "Bulgarian Lev"),
    cur!("BHD", 48, 3, "BHD", "Bahraini Dinar"),
    cur!("BIF", 108, 0, "FBu", "Burundi Franc"),
    cur!("BMD", 60, 2, "BD$", "Bermudian Dollar"),
    cur!("BND", 96, 2, "B$", "Brunei Dollar"),
    cur!("BOB", 68, 2, "Bs", "Boliviano"),
    cur!("BOV", 984, 2, "BOV", "Mvdol"),
    cur!("BRL", 986, 2, "R$", "Brazilian Real"),
    cur!("BSD", 44, 2, "B$", "Bahamian Dollar"),
    cur!("BTN", 64, 2, "Nu.", "Ngultrum"),
    cur!("BWP", 72, 2, "P", "Pula"),
    cur!("BYN", 933, 2, "Br", "Belarusian Ruble"),
    cur!("BZD", 84, 2, "BZ$", "Belize Dollar"),
    cur!("CAD", 124, 2, "CA$", "Canadian Dollar"),
    cur!("CDF", 976, 2, "FC", "Congolese Franc"),
    cur!("CHE", 947, 2, "CHE", "WIR Euro"),
    cur!("CHF", 756, 2, "CHF", "Swiss Franc"),
    cur!("CHW", 948, 2, "CHW", "WIR Franc"),
    cur!("CLF", 990, 4, "UF", "Unidad de Fomento"),
    cur!("CLP", 152, 0, "CLP$", "Chilean Peso"),
    cur!("CNY", 156, 2, "¥", "Yuan Renminbi"),
    cur!("COP", 170, 2, "COP$", "Colombian Peso"),
    cur!("COU", 970, 2, "COU", "Unidad de Valor Real"),
    cur!("CRC", 188, 2, "₡", "Costa Rican Colon"),
    cur!("CUC", 931, 2, "CUC$", "Peso Convertible"),
    cur!("CUP", 192, 2, "CUP$", "Cuban Peso"),
    cur!("CVE", 132, 2, "Esc", "Cabo Verde Escudo"),
    cur!("CZK", 203, 2, "Kč", "Czech Koruna"),
    cur!("DJF", 262, 0, "Fdj", "Djibouti Franc"),
    cur!("DKK", 208, 2, "kr", "Danish Krone"),
    cur!("DOP", 214, 2, "RD$", "Dominican Peso"),
    cur!("DZD", 12, 2, "DZD", "Algerian Dinar"),
    cur!("EGP", 818, 2, "E£", "Egyptian Pound"),
    cur!("ERN", 232, 2, "Nfk", "Nakfa"),
    cur!("ETB", 230, 2, "Br", "Ethiopian Birr"),
    cur!("EUR", 978, 2, "€", "Euro"),
    cur!("FJD", 242, 2, "FJ$", "Fiji Dollar"),
    cur!("FKP", 238, 2, "FK£", "Falkland Islands Pound"),
    cur!("GBP", 826, 2, "£", "Pound Sterling"),
    cur!("GEL", 981, 2, "₾", "Lari"),
    cur!("GHS", 936, 2, "₵", "Ghana Cedi"),
    cur!("GIP", 292, 2, "£", "Gibraltar Pound"),
    cur!("GMD", 270, 2, "D", "Dalasi"),
    cur!("GNF", 324, 0, "FG", "Guinean Franc"),
    cur!("GTQ", 320, 2, "Q", "Quetzal"),
    cur!("GYD", 328, 2, "G$", "Guyana Dollar"),
    cur!("HKD", 344, 2, "HK$", "Hong Kong Dollar"),
    cur!("HNL", 340, 2, "L", "Lempira"),
    cur!("HTG", 332, 2, "G", "Gourde"),
    cur!("HUF", 348, 2, "Ft", "Forint"),
    cur!("IDR", 360, 2, "Rp", "Rupiah"),
    cur!("ILS", 376, 2, "₪", "New Israeli Sheqel"),
    cur!("INR", 356, 2, "₹", "Indian Rupee"),
    cur!("IQD", 368, 3, "IQD", "Iraqi Dinar"),
    cur!("IRR", 364, 2, "IRR", "Iranian Rial"),
    cur!("ISK", 352, 0, "kr", "Iceland Krona"),
    cur!("JMD", 388, 2, "J$", "Jamaican Dollar"),
    cur!("JOD", 400, 3, "JOD", "Jordanian Dinar"),
    cur!("JPY", 392, 0, "¥", "Yen"),
    cur!("KES", 404, 2, "KSh", "Kenyan Shilling"),
    cur!("KGS", 417, 2, "с", "Som"),
    cur!("KHR", 116, 2, "៛", "Riel"),
    cur!("KMF", 174, 0, "CF", "Comorian Franc"),
    cur!("KPW", 408, 2, "₩", "North Korean Won"),
    cur!("KRW", 410, 0, "₩", "Won"),
    cur!("KWD", 414, 3, "KWD", "Kuwaiti Dinar"),
    cur!("KYD", 136, 2, "CI$", "Cayman Islands Dollar"),
    cur!("KZT", 398, 2, "₸", "Tenge"),
    cur!("LAK", 418, 2, "₭", "Lao Kip"),
    cur!("LBP", 422, 2, "L£", "Lebanese Pound"),
    cur!("LKR", 144, 2, "Rs", "Sri Lanka Rupee"),
    cur!("LRD", 430, 2, "L$", "Liberian Dollar"),
    cur!("LSL", 426, 2, "L", "Loti"),
    cur!("LYD", 434, 3, "LYD", "Libyan Dinar"),
    cur!("MAD", 504, 2, "MAD", "Moroccan Dirham"),
    cur!("MDL", 498, 2, "L", "Moldovan Leu"),
    cur!("MGA", 969, 2, "Ar", "Malagasy Ariary"),
    cur!("MKD", 807, 2, "ден", "Denar"),
    cur!("MMK", 104, 2, "K", "Kyat"),
    cur!("MNT", 496, 2, "₮", "Tugrik"),
    cur!("MOP", 446, 2, "MOP$", "Pataca"),
    cur!("MRU", 929, 2, "UM", "Ouguiya"),
    cur!("MUR", 480, 2, "₨", "Mauritius Rupee"),
    cur!("MVR", 462, 2, "Rf", "Rufiyaa"),
    cur!("MWK", 454, 2, "MK", "Malawi Kwacha"),
    cur!("MXN", 484, 2, "MX$", "Mexican Peso"),
    cur!("MXV", 979, 2, "MXV", "Mexican Unidad de Inversion"),
    cur!("MYR", 458, 2, "RM", "Malaysian Ringgit"),
    cur!("MZN", 943, 2, "MT", "Mozambique Metical"),
    cur!("NAD", 516, 2, "N$", "Namibia Dollar"),
    cur!("NGN", 566, 2, "₦", "Naira"),
    cur!("NIO", 558, 2, "C$", "Cordoba Oro"),
    cur!("NOK", 578, 2, "kr", "Norwegian Krone"),
    cur!("NPR", 524, 2, "₨", "Nepalese Rupee"),
    cur!("NZD", 554, 2, "NZ$", "New Zealand Dollar"),
    cur!("OMR", 512, 3, "OMR", "Rial Omani"),
    cur!("PAB", 590, 2, "B/.", "Balboa"),
    cur!("PEN", 604, 2, "S/", "Sol"),
    cur!("PGK", 598, 2, "K", "Kina"),
    cur!("PHP", 608, 2, "₱", "Philippine Peso"),
    cur!("PKR", 586, 2, "₨", "Pakistan Rupee"),
    cur!("PLN", 985, 2, "zł", "Zloty"),
    cur!("PYG", 600, 0, "₲", "Guarani"),
    cur!("QAR", 634, 2, "QAR", "Qatari Rial"),
    cur!("RON", 946, 2, "lei", "Romanian Leu"),
    cur!("RSD", 941, 2, "дин", "Serbian Dinar"),
    cur!("RUB", 643, 2, "₽", "Russian Ruble"),
    cur!("RWF", 646, 0, "FRw", "Rwanda Franc"),
    cur!("SAR", 682, 2, "SAR", "Saudi Riyal"),
    cur!("SBD", 90, 2, "SI$", "Solomon Islands Dollar"),
    cur!("SCR", 690, 2, "₨", "Seychelles Rupee"),
    cur!("SDG", 938, 2, "SDG", "Sudanese Pound"),
    cur!("SEK", 752, 2, "kr", "Swedish Krona"),
    cur!("SGD", 702, 2, "S$", "Singapore Dollar"),
    cur!("SHP", 654, 2, "£", "Saint Helena Pound"),
    cur!("SLE", 925, 2, "Le", "Leone"),
    cur!("SOS", 706, 2, "Sh", "Somali Shilling"),
    cur!("SRD", 968, 2, "SR$", "Surinam Dollar"),
    cur!("SSP", 728, 2, "SS£", "South Sudanese Pound"),
    cur!("STN", 930, 2, "Db", "Dobra"),
    cur!("SVC", 222, 2, "₡", "El Salvador Colon"),
    cur!("SYP", 760, 2, "S£", "Syrian Pound"),
    cur!("SZL", 748, 2, "E", "Lilangeni"),
    cur!("THB", 764, 2, "฿", "Baht"),
    cur!("TJS", 972, 2, "SM", "Somoni"),
    cur!("TMT", 934, 2, "m", "Turkmenistan New Manat"),
    cur!("TND", 788, 3, "TND", "Tunisian Dinar"),
    cur!("TOP", 776, 2, "T$", "Pa'anga"),
    cur!("TRY", 949, 2, "₺", "Turkish Lira"),
    cur!("TTD", 780, 2, "TT$", "Trinidad and Tobago Dollar"),
    cur!("TWD", 901, 2, "NT$", "New Taiwan Dollar"),
    cur!("TZS", 834, 2, "TSh", "Tanzanian Shilling"),
    cur!("UAH", 980, 2, "₴", "Hryvnia"),
    cur!("UGX", 800, 0, "USh", "Uganda Shilling"),
    cur!("USD", 840, 2, "$", "US Dollar"),
    cur!("USN", 997, 2, "USN", "US Dollar (Next day)"),
    cur!("UYI", 940, 0, "UYI", "Uruguay Peso en Unidades Indexadas"),
    cur!("UYU", 858, 2, "$U", "Peso Uruguayo"),
    cur!("UYW", 927, 4, "UYW", "Unidad Previsional"),
    cur!("UZS", 860, 2, "so'm", "Uzbekistan Sum"),
    cur!("VED", 926, 2, "Bs.D", "Bolivar Soberano"),
    cur!("VES", 928, 2, "Bs.S", "Bolivar Soberano"),
    cur!("VND", 704, 0, "₫", "Dong"),
    cur!("VUV", 548, 0, "VT", "Vatu"),
    cur!("WST", 882, 2, "WS$", "Tala"),
    cur!("XAF", 950, 0, "FCFA", "CFA Franc BEAC"),
    cur!("XAG", 961, 0, "XAG", "Silver"),
    cur!("XAU", 959, 0, "XAU", "Gold"),
    cur!("XCD", 951, 2, "EC$", "East Caribbean Dollar"),
    cur!("XCG", 532, 2, "Cg", "Caribbean Guilder"),
    cur!("XDR", 960, 0, "SDR", "SDR (Special Drawing Right)"),
    cur!("XOF", 952, 0, "CFA", "CFA Franc BCEAO"),
    cur!("XPD", 964, 0, "XPD", "Palladium"),
    cur!("XPF", 953, 0, "CFPF", "CFP Franc"),
    cur!("XPT", 962, 0, "XPT", "Platinum"),
    cur!("YER", 886, 2, "YER", "Yemeni Rial"),
    cur!("ZAR", 710, 2, "R", "Rand"),
    cur!("ZMW", 967, 2, "ZK", "Zambian Kwacha"),
    cur!("ZWG", 924, 2, "ZiG", "Zimbabwe Gold"),
];

/// Looks up ISO-4217 [`CurrencyInfo`] by 3-letter alphabetic code (case-insensitive, zero-alloc).
pub fn currency_info(code: &str) -> Option<&'static CurrencyInfo> {
    if code.len() != 3 || !code.is_ascii() {
        return None;
    }
    let b = code.as_bytes();
    let upper = [
        b[0].to_ascii_uppercase(),
        b[1].to_ascii_uppercase(),
        b[2].to_ascii_uppercase(),
    ];
    let key = core::str::from_utf8(&upper).ok()?;
    let idx = ISO_4217_CURRENCIES
        .binary_search_by_key(&key, |c| c.code)
        .ok()?;
    Some(&ISO_4217_CURRENCIES[idx])
}

/// Returns the complete slice of all active ISO-4217 currencies.
#[inline]
pub const fn list_currencies() -> &'static [CurrencyInfo] {
    ISO_4217_CURRENCIES
}

/// Returns the ISO-4217 minor-unit exponent for `code` (`0` for JPY/KRW/VND,
/// `3` for KWD/BHD/OMR, `4` for CLF/UYW, defaulting to `2` for unknown codes).
#[inline]
pub fn currency_minor_units(code: &str) -> u32 {
    currency_info(code).map_or(2, |c| u32::from(c.minor_units))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_is_strictly_sorted_and_has_over_165_currencies() {
        assert!(ISO_4217_CURRENCIES.len() >= 165);
        for w in ISO_4217_CURRENCIES.windows(2) {
            assert!(
                w[0].code < w[1].code,
                "ISO_4217_CURRENCIES must be strictly sorted: {} vs {}",
                w[0].code,
                w[1].code
            );
        }
        assert_eq!(currency_minor_units("JPY"), 0);
        assert_eq!(currency_minor_units("krw"), 0);
        assert_eq!(currency_minor_units("USD"), 2);
        assert_eq!(currency_minor_units("EUR"), 2);
        assert_eq!(currency_minor_units("KWD"), 3);
        assert_eq!(currency_minor_units("BHD"), 3);
        assert_eq!(currency_minor_units("CLF"), 4);
        assert_eq!(currency_info("chf").map(|c| c.numeric), Some(756));
    }
}
