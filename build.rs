fn main() {
    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "windows") {
        println!("cargo:rerun-if-changed=assets/ff-buddy.rc");
        println!("cargo:rerun-if-changed=assets/ff-buddy.ico");
        embed_resource::compile("assets/ff-buddy.rc", embed_resource::NONE)
            .manifest_required()
            .expect("could not embed ff-buddy's Windows icon");
    }
}
