const off = new Set();

function render() {
  const widest = {};
  const bars = [...document.querySelectorAll("[data-bar]")];
  for (const bar of bars) {
    let total = 0;
    for (const part of bar.querySelectorAll("[data-seg]")) {
      if (!off.has(part.dataset.seg)) total += Number(part.dataset.ms);
    }
    bar.total = total;
    widest[bar.dataset.bar] = Math.max(widest[bar.dataset.bar] || 0, total);
  }
  for (const bar of bars) {
    const scale = bar.dataset.bar === "overall" ? bar.total : widest[bar.dataset.bar];
    for (const part of bar.querySelectorAll("[data-seg]")) {
      const hidden = off.has(part.dataset.seg);
      part.style.display = hidden ? "none" : "";
      part.style.width = hidden || !scale ? "0%" : `${(Number(part.dataset.ms) * 100) / scale}%`;
    }
  }
  for (const button of document.querySelectorAll("[data-toggle]")) {
    const on = !off.has(button.dataset.toggle);
    button.setAttribute("aria-pressed", String(on));
    button.style.opacity = on ? "1" : "0.4";
  }
}

for (const button of document.querySelectorAll("[data-toggle]")) {
  button.addEventListener("click", () => {
    const key = button.dataset.toggle;
    if (off.has(key)) off.delete(key);
    else off.add(key);
    render();
  });
}
