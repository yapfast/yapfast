yapfast.register({
    event() {
        yapfast.call("http.fetch", { method: "GET", url: "https://api.example.com/version" });
    }
});
