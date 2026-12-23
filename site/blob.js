// The Blob at the top of the page: a clock at rest, a timer while one runs, a peek at news, and an open look.
const get = (id) => document.getElementById(id);
const blob = get("blob"), rest = get("blob-rest"), panel = get("blob-open"), text = get("blob-text");
const MINUTE = 60_000;

let open = false;
let peek = null; // { text, timeout }
let timer = null; // { ends, timeout }

const clock = (now) => now.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });

function left() {
  const seconds = timer ? Math.max(0, Math.ceil((timer.ends - Date.now()) / 1000)) : 60;
  return `${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, "0")}`;
}

function draw() {
  const now = new Date();
  const hour = now.getHours();
  text.textContent = peek ? peek.text : timer ? `Timer ${left()}` : clock(now);
  rest.setAttribute("aria-label", `${text.textContent}. Open the Blob`);
  get("blob-hello").textContent = hour < 5 || hour >= 18 ? "Good evening" : hour < 12 ? "Good morning" : "Good afternoon";
  get("blob-date").textContent = now.toLocaleDateString("en-GB", { weekday: "long", day: "numeric", month: "long" });
  get("blob-time").textContent = clock(now);
  get("timer-left").textContent = left();
  get("timer-button").textContent = timer ? "Stop" : "Start";
  blob.classList.toggle("peek", peek !== null);
}

function setOpen(value, refocus = false) {
  if (open === value) return;
  open = value;
  panel.inert = !open;
  rest.inert = open;
  rest.setAttribute("aria-expanded", String(open));
  blob.classList.toggle("is-open", open);
  if (open) blob.style.setProperty("--h", `${panel.offsetHeight}px`);
  else blob.style.removeProperty("--h");
  if (open) get("timer-button").focus({ preventScroll: true });
  else if (refocus) rest.focus({ preventScroll: true });
}

function say(news) {
  if (peek) clearTimeout(peek.timeout);
  const timeout = setTimeout(() => { peek = null; draw(); }, 2600);
  peek = { text: news, timeout };
  get("blob-news").textContent = news;
  draw();
}

function toggleTimer() {
  if (timer) {
    clearTimeout(timer.timeout);
    timer = null;
  } else {
    const timeout = setTimeout(() => { timer = null; say("Timer finished"); }, MINUTE);
    timer = { ends: Date.now() + MINUTE, timeout };
  }
  draw();
}

rest.addEventListener("click", () => setOpen(true));
get("try-blob").addEventListener("click", (event) => { event.stopPropagation(); setOpen(true); });
get("timer-button").addEventListener("click", toggleTimer);
panel.addEventListener("click", (event) => { if (event.target.closest("a")) setOpen(false); });
document.addEventListener("click", (event) => { if (!blob.contains(event.target)) setOpen(false); });
document.addEventListener("keydown", (event) => { if (event.key === "Escape") setOpen(false, true); });
document.addEventListener("focusin", (event) => { if (!blob.contains(event.target)) setOpen(false); });
document.querySelector(".flavours").addEventListener("change", (event) => say(`Flavour: ${event.target.value}`));

draw();
setInterval(draw, 1000);
