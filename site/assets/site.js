"use strict";

const copyStatus = document.getElementById("copy-status");
for (const button of document.querySelectorAll("[data-copy]")) {
  if (!navigator.clipboard?.writeText || !copyStatus) continue;
  const source = document.getElementById(button.dataset.copy);
  const command = source?.textContent.trim();
  if (!command) continue;
  const label = button.textContent;
  button.hidden = false;
  button.addEventListener("click", async () => {
    try {
      await navigator.clipboard.writeText(command);
      copyStatus.textContent = "Commands copied.";
      button.textContent = "Copied";
      setTimeout(() => { button.textContent = label; }, 1600);
    } catch {
      copyStatus.textContent = "Select the commands and copy them manually.";
      button.textContent = "Select and copy";
    }
  });
}
