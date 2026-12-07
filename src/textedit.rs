//! Правка текста в полях ввода. Позиция курсора считается в символах, не в байтах.

fn len(s: &str) -> usize {
    s.chars().count()
}

fn byte_at(s: &str, pos: usize) -> usize {
    s.char_indices().nth(pos).map_or(s.len(), |(i, _)| i)
}

/// Позиция не дальше конца строки.
pub fn clamp(s: &str, pos: usize) -> usize {
    pos.min(len(s))
}

/// Вставляет текст в позицию курсора; возвращает новую позицию (после вставки).
pub fn insert(s: &mut String, pos: usize, text: &str) -> usize {
    let pos = clamp(s, pos);
    s.insert_str(byte_at(s, pos), text);
    pos + len(text)
}

/// Backspace: удаляет символ слева от курсора; возвращает новую позицию.
pub fn delete_left(s: &mut String, pos: usize) -> usize {
    let pos = clamp(s, pos);
    if pos == 0 {
        return 0;
    }
    s.remove(byte_at(s, pos - 1));
    pos - 1
}

/// Delete: удаляет символ справа от курсора; позиция не меняется.
pub fn delete_right(s: &mut String, pos: usize) -> usize {
    let pos = clamp(s, pos);
    if pos < len(s) {
        s.remove(byte_at(s, pos));
    }
    pos
}

pub fn left(s: &str, pos: usize) -> usize {
    clamp(s, pos).saturating_sub(1)
}

pub fn right(s: &str, pos: usize) -> usize {
    clamp(s, pos + 1)
}

pub fn home() -> usize {
    0
}

pub fn end(s: &str) -> usize {
    len(s)
}

/// Выделение: нормализованный непустой диапазон `[a, b)` из курсора и якоря (оба в символах).
pub fn selection(s: &str, cursor: usize, anchor: Option<usize>) -> Option<(usize, usize)> {
    let a = clamp(s, anchor?);
    let c = clamp(s, cursor);
    (a != c).then(|| (a.min(c), a.max(c)))
}

/// Выделенный текст.
pub fn selected(s: &str, range: (usize, usize)) -> String {
    s.chars().skip(range.0).take(range.1 - range.0).collect()
}

/// Заменяет диапазон `[a, b)` текстом; возвращает позицию после вставки.
pub fn replace_range(s: &mut String, range: (usize, usize), text: &str) -> usize {
    let (a, b) = (clamp(s, range.0), clamp(s, range.1));
    let (ba, bb) = (byte_at(s, a), byte_at(s, b));
    s.replace_range(ba..bb, text);
    a + len(text)
}

/// Ввод и вставка: выделение заменяется, без выделения текст идёт в позицию курсора.
pub fn insert_sel(s: &mut String, cursor: usize, anchor: Option<usize>, text: &str) -> usize {
    match selection(s, cursor, anchor) {
        Some(r) => replace_range(s, r, text),
        None => insert(s, cursor, text),
    }
}

/// Backspace: выделение удаляется целиком, иначе символ слева.
pub fn backspace_sel(s: &mut String, cursor: usize, anchor: Option<usize>) -> usize {
    match selection(s, cursor, anchor) {
        Some(r) => replace_range(s, r, ""),
        None => delete_left(s, cursor),
    }
}

/// Delete: выделение удаляется целиком, иначе символ справа.
pub fn delete_sel(s: &mut String, cursor: usize, anchor: Option<usize>) -> usize {
    match selection(s, cursor, anchor) {
        Some(r) => replace_range(s, r, ""),
        None => delete_right(s, cursor),
    }
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Ctrl+влево: в начало слова слева.
pub fn word_left(s: &str, pos: usize) -> usize {
    let chars: Vec<char> = s.chars().collect();
    let mut p = clamp(s, pos);
    while p > 0 && !is_word(chars[p - 1]) {
        p -= 1;
    }
    while p > 0 && is_word(chars[p - 1]) {
        p -= 1;
    }
    p
}

/// Ctrl+вправо: в начало следующего слова.
pub fn word_right(s: &str, pos: usize) -> usize {
    let chars: Vec<char> = s.chars().collect();
    let mut p = clamp(s, pos);
    while p < chars.len() && is_word(chars[p]) {
        p += 1;
    }
    while p < chars.len() && !is_word(chars[p]) {
        p += 1;
    }
    p
}

/// Двойной щелчок: слово (или ряд знаков препинания) под позицией.
pub fn word_at(s: &str, pos: usize) -> (usize, usize) {
    let chars: Vec<char> = s.chars().collect();
    if chars.is_empty() {
        return (0, 0);
    }
    let i = clamp(s, pos).min(chars.len() - 1);
    let class = is_word(chars[i]);
    let mut a = i;
    while a > 0 && is_word(chars[a - 1]) == class {
        a -= 1;
    }
    let mut b = i + 1;
    while b < chars.len() && is_word(chars[b]) == class {
        b += 1;
    }
    (a, b)
}

/// Позиция символа (в символах) по смещению в байтах.
pub fn char_of_byte(s: &str, byte: usize) -> usize {
    s[..byte.min(s.len())].chars().count()
}

/// Смещение в байтах по позиции символа.
pub fn byte_of_char(s: &str, pos: usize) -> usize {
    byte_at(s, pos)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn insert_in_middle_russian() {
        let mut s = "привет".to_string();
        assert_eq!(insert(&mut s, 3, "ХХ"), 5);
        assert_eq!(s, "приХХвет");
    }

    #[test]
    fn insert_plain_cases() {
        let mut s = "абв".to_string();
        assert_eq!(insert(&mut s, 1, "_"), 2);
        assert_eq!(s, "а_бв");
        assert_eq!(insert(&mut s, 99, "!"), 5);
        assert_eq!(s, "а_бв!");
        let mut e = String::new();
        assert_eq!(insert(&mut e, 0, "x"), 1);
        assert_eq!(e, "x");
    }

    #[test]
    fn backspace_and_delete() {
        let mut s = "абв".to_string();
        assert_eq!(delete_left(&mut s, 2), 1);
        assert_eq!(s, "ав");
        assert_eq!(delete_left(&mut s, 0), 0);
        assert_eq!(s, "ав");
        assert_eq!(delete_right(&mut s, 0), 0);
        assert_eq!(s, "в");
        assert_eq!(delete_right(&mut s, 1), 1);
        assert_eq!(s, "в");
        let mut e = String::new();
        assert_eq!(delete_left(&mut e, 0), 0);
        assert_eq!(delete_right(&mut e, 5), 0);
    }

    #[test]
    fn emoji_is_one_char() {
        let mut s = "a😀b".to_string();
        assert_eq!(end(&s), 3);
        assert_eq!(delete_left(&mut s, 2), 1);
        assert_eq!(s, "ab");
        let mut t = "a😀b".to_string();
        assert_eq!(insert(&mut t, 2, "🎉"), 3);
        assert_eq!(t, "a😀🎉b");
        assert_eq!(delete_right(&mut t, 1), 1);
        assert_eq!(t, "a🎉b");
    }

    #[test]
    fn moves_and_clamp() {
        assert_eq!(left("абв", 0), 0);
        assert_eq!(left("абв", 2), 1);
        assert_eq!(left("абв", 10), 2);
        assert_eq!(right("абв", 2), 3);
        assert_eq!(right("абв", 3), 3);
        assert_eq!(right("", 0), 0);
        assert_eq!(home(), 0);
        assert_eq!(end("абв"), 3);
        assert_eq!(clamp("абв", 7), 3);
    }

    #[test]
    fn selection_basics() {
        assert_eq!(selection("абвгд", 4, Some(1)), Some((1, 4)));
        assert_eq!(selection("абвгд", 1, Some(4)), Some((1, 4)));
        assert_eq!(selection("абвгд", 2, Some(2)), None);
        assert_eq!(selection("абвгд", 2, None), None);
        assert_eq!(selection("абв", 9, Some(1)), Some((1, 3)));
        assert_eq!(selected("абвгд", (1, 4)), "бвг");
    }

    #[test]
    fn selection_replaces_and_deletes() {
        let mut s = "привет мир".to_string();
        assert_eq!(insert_sel(&mut s, 6, Some(0), "Х"), 1);
        assert_eq!(s, "Х мир");
        let mut t = "abcdef".to_string();
        assert_eq!(backspace_sel(&mut t, 1, Some(4)), 1);
        assert_eq!(t, "aef");
        assert_eq!(delete_sel(&mut t, 0, Some(1)), 0);
        assert_eq!(t, "ef");
        // без выделения — как обычные Backspace и Delete
        assert_eq!(backspace_sel(&mut t, 1, None), 0);
        assert_eq!(t, "f");
        assert_eq!(delete_sel(&mut t, 0, None), 0);
        assert_eq!(t, "");
        let mut u = "a😀b".to_string();
        assert_eq!(replace_range(&mut u, (1, 2), "zz"), 3);
        assert_eq!(u, "azzb");
    }

    #[test]
    fn words() {
        let s = "http://a.tv/live 12";
        assert_eq!(word_right(s, 0), 7);
        assert_eq!(word_right(s, 7), 9);
        assert_eq!(word_left(s, 19), 17);
        assert_eq!(word_left(s, 17), 12);
        assert_eq!(word_left(s, 0), 0);
        assert_eq!(word_right(s, 19), 19);
        assert_eq!(word_at("привет мир", 2), (0, 6));
        assert_eq!(word_at("привет мир", 7), (7, 10));
        assert_eq!(word_at("привет мир", 6), (6, 7));
        assert_eq!(word_at("привет", 6), (0, 6));
        assert_eq!(word_at("", 0), (0, 0));
    }

    #[test]
    fn byte_char_conversion() {
        assert_eq!(char_of_byte("абв", 4), 2);
        assert_eq!(byte_of_char("абв", 2), 4);
        assert_eq!(char_of_byte("abc", 99), 3);
    }
}
