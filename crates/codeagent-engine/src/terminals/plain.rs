//! Streaming plain-text view for terminal output. Original bytes live in the
//! artifact only. Never re-interpret untrusted text as screen control commands.
#[derive(Default, Clone, Copy)]
enum State {
    #[default]
    Text,
    Escape,
    Intermediate,
    Control,
    String,
    End,
}
#[derive(Default)]
pub(super) struct Plain {
    state: State,
    length: usize,
}
impl Plain {
    pub(super) fn write(&mut self, text: &str) -> String {
        let mut result = String::with_capacity(text.len());
        for c in text.chars() {
            use State::*;
            // OSC can include long OSC-52 clipboard data, split over many
            // reads. Keep only the state and discard the payload until ST/BEL.
            if matches!(self.state, String | End) {
                self.state = match c {
                    '\x07' | '\u{9c}' | '\x18' | '\x1a' => Text,
                    '\\' if matches!(self.state, End) => Text,
                    '\x1b' => End,
                    _ => String,
                };
                continue;
            }
            if c == '\x1b' {
                self.state = Escape;
                self.length = 0;
                continue;
            }
            if matches!(c, '\x18' | '\x1a') {
                self.state = Text;
                continue;
            }
            if !matches!(self.state, Text) {
                self.length += 1;
                if self.length > 256 {
                    self.state = Text;
                }
            }
            self.state = match self.state {
                Escape => match c {
                    '[' => Control,
                    ']' | 'P' | 'X' | '^' | '_' => String,
                    '\x20'..='\x2f' => Intermediate,
                    _ => Text,
                },
                Intermediate => {
                    if ('\x20'..='\x2f').contains(&c) {
                        Intermediate
                    } else {
                        Text
                    }
                }
                Control => {
                    if ('\x20'..='\x3f').contains(&c) {
                        Control
                    } else {
                        Text
                    }
                }
                _ => match c {
                    '\u{9b}' => {
                        self.length = 0;
                        Control
                    }
                    '\u{90}' | '\u{98}' | '\u{9d}'..='\u{9f}' => String,
                    '\u{061c}'
                    | '\u{200e}'
                    | '\u{200f}'
                    | '\u{202a}'..='\u{202e}'
                    | '\u{2066}'..='\u{2069}' => Text,
                    _ => {
                        if !c.is_control() || matches!(c, '\n' | '\t') {
                            result.push(c);
                        }
                        Text
                    }
                },
            };
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hides_controls_even_when_split_at_every_character() {
        for (input, expected) in [
            ("hi\u{1b}]52;c;untrusted\u{7} end", "hi end"),
            ("a\u{1b}[32mb\u{1b}[0m\u{9b}2Jc", "abc"),
            ("\u{9d}ignore\u{9c}保留\u{1b}Pmore\u{1b}\\行\n", "保留行\n"),
            ("文本\u{202e}内容\u{2069}\u{1b}]unfinished", "文本内容"),
            ("问\u{1b}(B题", "\u{95ee}题"),
        ] {
            let mut parser = Plain::default();
            let result = input
                .chars()
                .map(|c| parser.write(&c.to_string()))
                .collect::<String>();
            assert_eq!(result, expected);
        }
    }
}
