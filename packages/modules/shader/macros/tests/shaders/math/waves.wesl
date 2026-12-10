fn pulse(t: f32, speed: f32) -> f32 {
    return clamp(t * speed * 0.2, 0.0, 0.5);
}
