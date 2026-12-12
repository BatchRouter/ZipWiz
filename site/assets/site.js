"use strict";

const copyStatus = document.getElementById("copy-status");
for (const button of document.querySelectorAll("[data-copy]")) {
  if (!navigator.clipboard?.writeText || !copyStatus) continue;
  const source = document.getElementById(button.dataset.copy);
  if (!source) continue;
  button.hidden = false;
  button.addEventListener("click", async () => {
    try {
      await navigator.clipboard.writeText(source.textContent.trim());
      copyStatus.textContent = "Commands copied.";
      button.textContent = "Copied";
      setTimeout(() => { button.textContent = "Copy commands"; }, 1600);
    } catch {
      copyStatus.textContent = "Select the commands and copy them manually.";
      button.textContent = "Select and copy";
    }
  });
}
