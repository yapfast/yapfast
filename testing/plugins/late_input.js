yapfast.register({
    input() {
        yapfast.call("voice.go_live", { resolution: "1080", fps: 120 });
        const end = Date.now() + 10;
        while (Date.now() < end) {}
    }
});
