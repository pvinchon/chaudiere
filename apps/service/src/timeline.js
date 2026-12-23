const map = document.querySelector('nav[aria-label="Flow"]');

function track() {
  const sections = [...document.querySelectorAll("[data-section]")];
  const reached = sections.filter((section) => section.getBoundingClientRect().top < 100);
  const here = reached.at(-1) ?? sections[0];
  const links = [...map.querySelectorAll("a[href]")];
  const link = links.find((candidate) => candidate.hash === `#${here?.id}`);
  if (!link || link.hasAttribute("aria-current")) return;
  for (const other of links) other.removeAttribute("aria-current");
  link.setAttribute("aria-current", "location");
  const frame = map.getBoundingClientRect();
  const box = link.getBoundingClientRect();
  map.scrollTop += Math.min(0, box.top - frame.top) + Math.max(0, box.bottom - frame.bottom);
}

function unfold(hash = "") {
  const details = document.getElementById(hash.slice(1))?.querySelector("details");
  if (details) details.open = true;
}

map.addEventListener("click", (event) => unfold(event.target.closest("a[href]")?.hash));

for (const button of document.querySelectorAll("[data-fold]")) {
  button.addEventListener("click", () => {
    for (const details of document.querySelectorAll("[data-section] > details")) {
      details.open = button.dataset.fold === "open";
    }
  });
}

addEventListener("scroll", track, { passive: true });
unfold(location.hash);
track();
