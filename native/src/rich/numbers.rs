//! Numbers as lists write them.

const CHINESE: [&str; 10] = ["〇", "一", "二", "三", "四", "五", "六", "七", "八", "九"];

fn roman(mut n: u32) -> String {
    const PARTS: [(u32, &str); 13] = [(1000, "m"), (900, "cm"), (500, "d"), (400, "cd"), (100, "c"), (90, "xc"), (50, "l"), (40, "xl"), (10, "x"), (9, "ix"), (5, "v"), (4, "iv"), (1, "i")];
    let mut s = String::new();
    for (v, r) in PARTS {
        while n >= v {
            s += r;
            n -= v;
        }
    }
    s
}
/// a to z, then aa, bb, cc as Word has it
fn letters(n: u32) -> String {
    if n == 0 {
        return String::new();
    }
    let c = char::from(b'a' + ((n - 1) % 26) as u8);
    std::iter::repeat_n(c, ((n - 1) / 26 + 1).min(20) as usize).collect()
}
fn chinese(n: u32) -> String {
    let digit = |d: u32| CHINESE[(d % 10) as usize];
    match n {
        0..=9 => digit(n).into(),
        10..=19 => format!("十{}", if n == 10 { "" } else { digit(n) }),
        20..=99 => format!("{}十{}", digit(n / 10), if n % 10 == 0 { "" } else { digit(n) }),
        100..=999 => {
            let rest = n % 100;
            let tail = match rest {
                0 => String::new(),
                1..=9 => format!("零{}", digit(rest)),
                10..=19 => format!("一{}", chinese(rest)),
                _ => chinese(rest),
            };
            format!("{}百{tail}", digit(n / 100))
        }
        _ => n.to_string(),
    }
}

/// A number in one of Word's ways to write it
pub fn number(n: u32, way: &str) -> String {
    match way {
        "lowerLetter" => letters(n),
        "upperLetter" => letters(n).to_uppercase(),
        "lowerRoman" => roman(n),
        "upperRoman" => roman(n).to_uppercase(),
        "chineseCounting" | "chineseCountingThousand" | "chineseLegalSimplified" | "ideographDigital" | "taiwaneseCounting" | "taiwaneseCountingThousand" | "japaneseCounting" => chinese(n),
        "ideographTraditional" => "甲乙丙丁戊己庚辛壬癸".chars().nth((n.max(1) as usize - 1) % 10).map(String::from).unwrap_or_default(),
        "ideographZodiac" => "子丑寅卯辰巳午未申酉戌亥".chars().nth((n.max(1) as usize - 1) % 12).map(String::from).unwrap_or_default(),
        "decimalEnclosedCircle" | "decimalEnclosedCircleChinese" => (1..=20).contains(&n).then(|| char::from_u32(0x2460 + n - 1)).flatten().map_or_else(|| n.to_string(), String::from),
        "decimalZero" => format!("{n:02}"),
        "decimalFullWidth" => n.to_string().chars().map(|c| char::from_u32(c as u32 + 0xfee0).unwrap_or(c)).collect(),
        "numberInDash" => format!("- {n} -"),
        "ordinal" => {
            let end = match (n % 100, n % 10) {
                (11..=13, _) => "th",
                (_, 1) => "st",
                (_, 2) => "nd",
                (_, 3) => "rd",
                _ => "th",
            };
            format!("{n}{end}")
        }
        "none" => String::new(),
        _ => n.to_string(),
    }
}

/// The same for the ways PowerPoint has: `arabicPeriod`, `alphaLcParenR`, ...
pub fn slide_number(n: u32, way: &str) -> String {
    const WAYS: [(&str, &str); 6] = [("alphaLc", "lowerLetter"), ("alphaUc", "upperLetter"), ("romanLc", "lowerRoman"), ("romanUc", "upperRoman"), ("circleNum", "decimalEnclosedCircle"), ("ea1", "chineseCounting")];
    let s = number(n, WAYS.iter().find(|(k, _)| way.starts_with(k)).map_or("", |w| w.1));
    if way.ends_with("ParenBoth") {
        format!("({s})")
    } else if way.ends_with("ParenR") {
        format!("{s})")
    } else if way.ends_with("Period") {
        format!("{s}{}", if way.ends_with("DbPeriod") { "．" } else { "." })
    } else if way.ends_with("Minus") {
        format!("{s}-")
    } else {
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_numbers() {
        let all = |way: &str, list: &[u32]| list.iter().map(|n| number(*n, way)).collect::<Vec<_>>().join(" ");
        assert_eq!(all("lowerLetter", &[1, 26, 27, 53]), "a z aa aaa");
        assert_eq!(all("upperRoman", &[4, 9, 1999]), "IV IX MCMXCIX");
        assert_eq!(all("chineseCounting", &[1, 10, 11, 20, 35, 100, 105, 112, 230]), "一 十 十一 二十 三十五 一百 一百零五 一百一十二 二百三十");
        assert_eq!(all("decimalEnclosedCircle", &[1, 20, 21]), "① ⑳ 21");
        assert_eq!(all("ordinal", &[1, 2, 3, 11, 21]), "1st 2nd 3rd 11th 21st");
        assert_eq!((slide_number(3, "arabicPeriod"), slide_number(2, "alphaLcParenR"), slide_number(1, "arabicParenBoth"), slide_number(2, "ea1ChsPeriod")), ("3.".into(), "b)".into(), "(1)".into(), "二.".into()));
    }
}
