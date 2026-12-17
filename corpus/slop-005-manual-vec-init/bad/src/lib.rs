// NOTE: corpus begin bad-vec pattern=manual-vec-init expect=finding
pub fn default_ports() -> Vec<u16> {
    let mut ports = Vec::new();
    ports.push(80);
    ports.push(443);
    ports
}
// NOTE: corpus end bad-vec
