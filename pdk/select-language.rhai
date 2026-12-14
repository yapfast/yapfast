// Operate only on cargo-generate's temporary copy of the selected PDK.
let language = variable::get("language");
for folder in ["assemblyscript", "tinygo", "rust", "c", "zig"] {
    if folder != language {
        file::delete(folder);
    }
}
for path in ["examples", "README.md", ".gitignore", "target", "Cargo.lock",
             "node_modules", "build", "template/README.md", "template/.gitignore",
             "template/yapfast-plugin.json", "template/plugin.wasm", "template/target",
             "template/Cargo.lock", "template/.zig-cache"] {
    file::delete(language + "/" + path);
}
