// Keep only the selected language's self-contained PDK and starter.
let language = variable::get("language");
for folder in ["assemblyscript", "tinygo", "rust", "c", "zig"] {
    if folder != language && file::exists(folder) {
        file::delete(folder);
    }
}
