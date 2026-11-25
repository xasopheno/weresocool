#![warn(
    clippy::nursery,
    clippy::suspicious,
    clippy::correctness,
    clippy::complexity,
    // clippy::restriction,
    // clippy::pedantic,
    // clippy::cargo,
)]

pub use weresocool_analyze as analyze;
pub use weresocool_ast as ast;
pub use weresocool_core::*;
pub use weresocool_error as error;
pub use weresocool_instrument as instrument;
pub use weresocool_parser as parser;
pub use weresocool_shared as shared;
/// The snapshot harness (`just test_snapshot`) and the suites that render
/// pieces. Not part of the library a host links.
#[cfg(any(test, feature = "testing"))]
pub mod testing;
