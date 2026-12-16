const play = document.querySelector("#play");
const video = document.querySelector("video");
if (video) {
  play.addEventListener("click", async function playDemo(event) {
    if (event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
    event.preventDefault();
    play.hidden = true;
    video.hidden = false;
    video.focus();
    try {
      await video.play();
    } catch {
      video.hidden = true;
      play.hidden = false;
      play.removeEventListener("click", playDemo);
      play.querySelector("span").textContent = "Watch on Google Drive ↗";
      play.focus();
    }
  });
}

const word = document.querySelector("#word");
const result = document.querySelector("#result");
const initialMessage = result.textContent;

function checkWord() {
  const correct = word.value === "distance";
  result.textContent = correct ? "3 km/h · The variable names match." : initialMessage;
  word.closest(".editor").classList.toggle("fixed", correct);
}

word.addEventListener("focus", () => word.select());
word.addEventListener("input", checkWord);
document.querySelector("#reset").addEventListener("click", () => {
  word.value = word.defaultValue;
  checkWord();
  word.focus();
});
