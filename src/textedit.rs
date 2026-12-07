//! Правка текста в полях ввода. Позиция курсора считается в символах, не в байтах.

/// Метка курсора, которую видно в поле.
pub const CARET: char = '▏';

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

/// Копия строки с меткой курсора в позиции `pos`.
pub fn with_caret(value: &str, pos: usize) -> String {
    let mut out = value.to_string();
    let b = byte_at(&out, pos);
    out.insert(b, CARET);
    out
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
        assert_eq!(with_caret("a😀b", 2), "a😀▏b");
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
    fn caret_marks() {
        assert_eq!(with_caret("", 0), "▏");
        assert_eq!(with_caret("абв", 0), "▏абв");
        assert_eq!(with_caret("абв", 1), "а▏бв");
        assert_eq!(with_caret("абв", 3), "абв▏");
        assert_eq!(with_caret("абв", 50), "абв▏");
    }
}
