use rusqlite::{Connection, functions::FunctionFlags};

/// Apply the same predicate before scoring and before LIMIT on every page.
/// A sync can replace a mirror's text while a ranked snapshot is still active.
pub(crate) fn register_quality_filter(conn: &Connection) -> rusqlite::Result<()> {
    conn.create_scalar_function(
        "discover_synced_ok",
        1,
        FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC,
        |ctx| Ok(recommendable(&ctx.get::<String>(0)?)),
    )
}

const MIN_BODY_CHARS: usize = 4;

fn recommendable(text: &str) -> bool {
    // Sync appends hashtags to the body. Don't qualify a post on tags or URLs alone.
    let body_chars = text
        .split_whitespace()
        .filter(|word| !word.starts_with('#') && super::candidates::is_unlinked_word(word))
        .flat_map(str::chars)
        .filter(|c| c.is_alphanumeric());
    if body_chars.take(MIN_BODY_CHARS).count() < MIN_BODY_CHARS {
        return false;
    }

    let mut normalized: String = text
        .chars()
        .map(|c| match c {
            '！'..='～' => ((c as u32 - 0xfee0) as u8 as char).to_ascii_lowercase(),
            _ => c.to_ascii_lowercase(),
        })
        .collect();
    // Check the abbreviation before removing spaces. SDK and JDK are not offers.
    let dk = normalized
        .split(|c: char| !c.is_ascii_alphabetic())
        .any(|s| s == "dk");
    normalized.retain(|c| !c.is_whitespace());
    !is_listing(&normalized, dk)
}

fn is_listing(text: &str, dk: bool) -> bool {
    let contains = |terms: &[&str]| terms.iter().any(|term| text.contains(term));
    let starts = |terms: &[&str]| terms.iter().any(|term| text.starts_with(term));

    // Look for a solicitation, not the subject alone. In particular, keep
    // questions about a topic and reports of scams even when they quote prices.
    if starts(&["求问", "为什么", "如何", "大家怎么看"])
        || contains(&["防骗", "被骗", "避雷", "诈骗", "举报", "代课老师"])
    {
        return false;
    }

    let sale = starts(&["求购", "出售", "低价出", "便宜出", "收门票", "出门票"])
        || starts(&["出自用", "转让一", "转让闲置", "出一辆", "出一台"])
        || contains(&[
            "出闲置",
            "出二手",
            "收二手",
            "闲置出手",
            "闲置转让",
            "二手转让",
        ]);
    if sale {
        return true;
    }

    let service =
        dk || contains(&[
            "代课",
            "d课",
            "代写",
            "d写",
            "代考",
            "代签",
            "刷课",
            "包作业",
        ]) || contains(&["跑腿", "代取", "代拿", "清灰", "交换人生"]);
    if service
        && (starts(&["求", "找", "接", "蹲", "可接", "需要", "承接", "长期"])
            || contains(&["求代", "找代", "接代", "接跑腿", "找跑腿", "接单"])
            || contains(&["有人代课", "有没有代课", "跑腿代取", "跑腿代拿"]))
    {
        return true;
    }

    let trade = contains(&[
        "二手",
        "闲置",
        "转让",
        "出售",
        "求购",
        "收购",
        "出门票",
        "收门票",
    ]) || (starts(&["出", "收"]) && !starts(&["出门", "出发", "出现", "收到", "收获"]));
    if !service && !trade {
        return false;
    }
    let price = text.contains(['￥', '¥'])
        || text
            .match_indices(|c: char| c.is_ascii_digit())
            .any(|(i, _)| text[i + 1..].starts_with(['元', '块', 'r']));
    price
        || contains(&["私聊", "私信", "加v", "联系我", "滴滴", "有意者"])
        || contains(&["自提", "面交", "可刀", "可议", "有偿", "价格私"])
}

#[cfg(test)]
mod tests {
    use super::recommendable;

    #[test]
    fn excludes_solicitations_and_empty_mirrors() {
        for text in [
            "求明早一二节代课",
            "明天有接代课的吗",
            "找明天56节ＤＫ女 有偿",
            "接代写实验报告",
            "跑腿代取快递",
            "转让一辆自行车",
            "校内跑 腿接单，代取快递",
            "代拿外卖 3r",
            "上门清灰，加V",
            "出闲置台灯",
            "出显示器 ２５０元 自提",
            "【二手市场】自行车可刀",
            "求购一本高数教材",
            "收门票两张",
            " ",
            "顶！",
            "#校园生活 #校园风景",
            "https://example.org\n#校园生活",
        ] {
            assert!(!recommendable(text), "{text}");
        }
    }

    #[test]
    fn preserves_topic_discussions_and_unrelated_words() {
        for text in [
            "有人在用新的Android SDK吗",
            "Java JDK 怎么更新？",
            "求问代课老师的答疑时间",
            "最近代课广告也太多了吧",
            "为什么跑腿收费涨到了5元？",
            "二手交易被骗了怎么举报？",
            "哪里有闲置教室可以自习",
            "图书馆有二手书捐赠活动吗？",
            "出门吃饭花了20元",
            "收到了奖学金500元",
            "大家周末去哪儿玩？\n#校园生活",
        ] {
            assert!(recommendable(text), "{text}");
        }
    }
}
