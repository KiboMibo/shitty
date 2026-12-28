//! The terminal WGSL, compiled by the render pipeline and validated by
//! naga in tests. Kept as a separate file so it can be inspected alone.

pub const WGSL: &str = include_str!("terminal.wgsl");

#[cfg(test)]
mod tests {
    use super::WGSL;

    #[test]
    fn wgsl_parses_and_validates() {
        let module = naga::front::wgsl::parse_str(WGSL).expect("WGSL parses");
        let mut validator =
            naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all());
        validator.validate(&module).expect("WGSL validates");
    }
}
