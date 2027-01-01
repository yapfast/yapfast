let waiting;
function log(message, level = "info") {
    yapfast.post("log", { level, message });
}
yapfast.register({
    command({ options: { port } }) {
        const answer = yapfast.call("net.connect", { host: "127.0.0.1", port });
        waiting = answer.pending?.tag;
        return { notice: { text: waiting ? `Connecting to port ${port}…` : "Not connecting: " + JSON.stringify(answer) } };
    },
    event({ results }) {
        for (const { call, answer } of results) {
            if (String(call) !== waiting) continue;
            if (!answer.ok) {
                log("The connection didn't open: " + JSON.stringify(answer), "error");
                waiting = undefined;
                continue;
            }
            const { socket, news, data_base64, reason } = answer.ok;
            if (news === "connected") yapfast.call("net.send", { socket, text: "hello\n" });
            if (news === "data") {
                log("It answered: " + data_base64);
                yapfast.call("net.close", { socket });
            }
            if (news === "closed") {
                log("Closed: " + reason);
                waiting = undefined;
            }
        }
    }
});
