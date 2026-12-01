use glam::Vec2;
use std::collections::HashSet;
pub use winit::event::MouseButton;
pub use winit::keyboard::KeyCode;

/// Keyboard and mouse state for the current frame.
#[derive(Debug, Default, Clone)]
pub struct Input {
    keys_down: HashSet<KeyCode>,
    keys_pressed: HashSet<KeyCode>,
    keys_released: HashSet<KeyCode>,
    buttons_down: HashSet<MouseButton>,
    buttons_pressed: HashSet<MouseButton>,
    buttons_released: HashSet<MouseButton>,
    mouse_delta: Vec2,
    cursor_position: Vec2,
    scroll: f32,
    text: String,
}

impl Input {
    /// Is the key currently held?
    pub fn key_down(&self, key: KeyCode) -> bool {
        self.keys_down.contains(&key)
    }
    /// Was the key pressed this frame?
    pub fn key_pressed(&self, key: KeyCode) -> bool {
        self.keys_pressed.contains(&key)
    }
    /// Was the key released this frame?
    pub fn key_released(&self, key: KeyCode) -> bool {
        self.keys_released.contains(&key)
    }
    pub fn mouse_down(&self, button: MouseButton) -> bool {
        self.buttons_down.contains(&button)
    }
    pub fn mouse_pressed(&self, button: MouseButton) -> bool {
        self.buttons_pressed.contains(&button)
    }
    pub fn mouse_released(&self, button: MouseButton) -> bool {
        self.buttons_released.contains(&button)
    }
    /// Raw mouse movement this frame (unaffected by cursor grab).
    pub fn mouse_delta(&self) -> Vec2 {
        self.mouse_delta
    }
    /// Cursor position in physical window pixels.
    pub fn cursor_position(&self) -> Vec2 {
        self.cursor_position
    }
    /// Scroll wheel movement this frame, in "lines".
    pub fn scroll(&self) -> f32 {
        self.scroll
    }

    /// Printable text typed this frame (respects keyboard layout and shift).
    /// Use with key presses of Backspace/Enter for text fields.
    pub fn typed_text(&self) -> &str {
        &self.text
    }

    /// -1, 0 or 1 depending on which of two keys is held.
    pub fn axis(&self, negative: KeyCode, positive: KeyCode) -> f32 {
        (self.key_down(positive) as i32 - self.key_down(negative) as i32) as f32
    }

    // ---- fed by the engine / tests ----

    pub fn press_key(&mut self, key: KeyCode) {
        if self.keys_down.insert(key) {
            self.keys_pressed.insert(key);
        }
    }
    pub fn release_key(&mut self, key: KeyCode) {
        if self.keys_down.remove(&key) {
            self.keys_released.insert(key);
        }
    }
    pub fn press_button(&mut self, button: MouseButton) {
        if self.buttons_down.insert(button) {
            self.buttons_pressed.insert(button);
        }
    }
    pub fn release_button(&mut self, button: MouseButton) {
        if self.buttons_down.remove(&button) {
            self.buttons_released.insert(button);
        }
    }
    pub fn add_mouse_motion(&mut self, delta: Vec2) {
        self.mouse_delta += delta;
    }
    pub fn add_text(&mut self, text: &str) {
        self.text.extend(text.chars().filter(|c| !c.is_control()));
    }
    pub fn set_cursor_position(&mut self, pos: Vec2) {
        self.cursor_position = pos;
    }
    pub fn add_scroll(&mut self, amount: f32) {
        self.scroll += amount;
    }
    /// Release everything (e.g. when the window loses focus).
    pub fn clear(&mut self) {
        for k in self.keys_down.drain() {
            self.keys_released.insert(k);
        }
        for b in self.buttons_down.drain() {
            self.buttons_released.insert(b);
        }
    }
    /// Clear per-frame state. Called by the engine after `Game::update`.
    pub fn end_frame(&mut self) {
        self.keys_pressed.clear();
        self.keys_released.clear();
        self.buttons_pressed.clear();
        self.buttons_released.clear();
        self.mouse_delta = Vec2::ZERO;
        self.scroll = 0.0;
        self.text.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pressed_is_only_true_for_one_frame() {
        let mut input = Input::default();
        input.press_key(KeyCode::KeyW);
        assert!(input.key_pressed(KeyCode::KeyW) && input.key_down(KeyCode::KeyW));
        input.end_frame();
        assert!(!input.key_pressed(KeyCode::KeyW) && input.key_down(KeyCode::KeyW));
        input.press_key(KeyCode::KeyW); // OS key repeat must not re-trigger
        assert!(!input.key_pressed(KeyCode::KeyW));
        input.release_key(KeyCode::KeyW);
        assert!(input.key_released(KeyCode::KeyW) && !input.key_down(KeyCode::KeyW));
        assert_eq!(input.axis(KeyCode::KeyS, KeyCode::KeyW), 0.0);
    }
}
