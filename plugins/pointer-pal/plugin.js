let x = -48, y = -48, frame = 0, jump = 0;
let asleep = false, previous, stillSince;
function draw() {
    const cell = jump ? 4 : asleep ? 3 : frame;
    const cat = { id: "cat", image: "cat", x, y, width: 48, height: 48,
        crop: [cell * 32, 0, 32, 32], clickable: true };
    yapfast.call("overlay.set", { sprites: [cat], fps: asleep ? 2 : 12 });
}
function step({ at_ms, width, height, pointer }) {
    if (stillSince === undefined) {
        x = width / 2;
        y = height / 2;
        stillSince = at_ms;
    }
    if (previous?.[0] !== pointer?.[0] || previous?.[1] !== pointer?.[1]) {
        previous = pointer;
        stillSince = at_ms;
        asleep = false;
    }
    if (jump) jump--;
    if (!pointer) {
        frame = 0;
        return;
    }
    const dx = pointer[0] - 24 - x, dy = pointer[1] + 8 - y;
    const distance = Math.hypot(dx, dy);
    if (distance > 28) {
        x += 7 * dx / distance;
        y += 7 * dy / distance;
        frame = frame === 1 ? 2 : 1;
    } else {
        frame = 0;
        asleep = at_ms - stillSince > 10000;
    }
}
yapfast.register({
    activate: draw,
    input(event) {
        if (event.kind === "overlay_frame") step(event);
        else if (event.kind === "overlay_click") {
            jump = 4;
            asleep = false;
        } else return;
        draw();
    }
});
