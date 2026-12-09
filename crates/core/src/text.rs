//! 接口里的文本清洗。

/// 去掉 HTML 标签、解码常见实体、把连续空白合并成一个空格
#[must_use]
pub fn clean_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_tag = false;
    for ch in text.chars() {
        match (in_tag, ch) {
            (false, '<') => {
                in_tag = true;
                out.push(' ');
            }
            (true, '>') => in_tag = false,
            (true, _) => {}
            (false, c) => out.push(c),
        }
    }
    let decoded = out
        .replace("&nbsp;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&");
    let words: Vec<&str> = decoded.split_whitespace().collect();
    words.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_text_strips_html_and_empty() {
        assert_eq!(clean_text("<img src=\"x\">好吃\n\n "), "好吃");
        assert_eq!(clean_text(""), "");
        assert_eq!(clean_text("a&amp;b &lt;c&gt;"), "a&b <c>");
    }
}
