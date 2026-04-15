//! Generated protobuf + gRPC bindings for the splitter services.
//!
//! Populated by `build.rs` using `tonic-build`. The module layout mirrors the Go `pb/`
//! directory structure.

pub mod atoms {
    pub mod splitter {
        include!(concat!(env!("OUT_DIR"), "/atoms.splitter.rs"));

        #[allow(clippy::module_inception)]
        pub mod r#private {
            include!(concat!(env!("OUT_DIR"), "/atoms.splitter.private.rs"));
        }

        pub mod lib {
            pub mod service {
                pub mod location {
                    include!(concat!(
                        env!("OUT_DIR"),
                        "/atoms.splitter.lib.service.location.rs"
                    ));
                }
                // NOTE: the session.proto file declares
                //   package atoms.splitter.lib.service.service
                // (the extra `.service` is present in the Go upstream). Prost-generated
                // code references its own symbols via the exact package path, so we mirror
                // the path name exactly here: `lib::service::service`. A top-level
                // `session` alias is provided below for ergonomics.
                #[allow(clippy::module_inception)]
                pub mod service {
                    include!(concat!(
                        env!("OUT_DIR"),
                        "/atoms.splitter.lib.service.service.rs"
                    ));
                }
                pub use self::service as session;
            }
        }
    }
}
