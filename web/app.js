"use strict";
const $ = (s) => document.querySelector(s),
  items = $("#items"),
  statusLine = $("#status"),
  progress = $("progress"),
  dialog = $("dialog");
let files = [],
  busy = false;
const valid = (s) => /^[a-f0-9]{32}$/.test(s);
function pair(key) {
  localStorage.setItem("phone", key);
  $("#pair").textContent = "Ключ сохранён";
  statusLine.textContent = "Ключ сохранён на устройстве";
}
// A QR fragment is never part of an HTTP request. Remove it from history immediately.
function readKey() {
  const k = location.hash.slice(1);
  if (valid(k)) {
    history.replaceState(null, "", "/");
    pair(k);
  } else if (localStorage.phone) $("#pair").textContent = "Ключ сохранён";
}
readKey();
window.onhashchange = readKey;
// Installed iOS apps may have storage separate from the Safari QR landing page.
$("#pair").onclick = () => {
  $("#copy").hidden = !valid(localStorage.phone);
  dialog.showModal();
};
$("#copy").onclick = async () => {
  try {
    await navigator.clipboard.writeText(localStorage.phone);
    statusLine.textContent = "Ключ скопирован";
    dialog.close();
  } catch {
    $("#token").value = localStorage.phone;
    $("#token").select();
  }
};
$("#cancel").onclick = () => dialog.close();
$("form").onsubmit = (e) => {
  e.preventDefault();
  pair($("#token").value);
  e.target.reset();
  dialog.close();
};
function render() {
  items.querySelectorAll("img").forEach((i) => URL.revokeObjectURL(i.src));
  items.replaceChildren();
  $("#count").textContent =
    "К отправке" + (files.length ? " · " + files.length : "");
  $("#clear").hidden = !files.length || busy;
  $("#sources").disabled = busy;
  $("#send").disabled = busy || !files.length;
  $("#pair").disabled = busy;
  files.forEach((f, i) => {
    const row = document.createElement("div");
    row.className = "row";
    if (/^image\/(png|jpeg|webp|heic|gif)$/i.test(f.type)) {
      const img = new Image();
      img.src = URL.createObjectURL(f);
      img.alt = "";
      img.onerror = () => (img.hidden = true);
      row.append(img);
    }
    const span = document.createElement("span");
    span.textContent = f.name;
    row.append(span);
    const del = document.createElement("button");
    del.textContent = "×";
    del.ariaLabel = "Удалить " + f.name;
    del.disabled = busy;
    del.onclick = () => {
      files.splice(i, 1);
      render();
    };
    row.append(del);
    items.append(row);
  });
}
document.querySelectorAll("label input").forEach(
  (input) =>
    (input.onchange = () => {
      files.push(...input.files);
      input.value = "";
      statusLine.textContent = "";
      render();
    }),
);
$("#clear").onclick = () => {
  files = [];
  render();
};
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
// Only SDP crosses HTTPS. ICE checks originate at the phone, even when Safari
// hides local candidates. Ordered SCTP plus the final receipt defines one batch.
async function transfer(total) {
  const pc = new RTCPeerConnection({ iceServers: [] });
  try {
    const dc = pc.createDataChannel("files");
    let receipt;
    dc.onmessage = (e) => (receipt = e.data);
    await pc.setLocalDescription(await pc.createOffer());
    const res = await fetch("/offer", {
      method: "POST",
      headers: {
        "Content-Type": "application/json",
        Authorization: "Bearer " + localStorage.phone,
      },
      body: JSON.stringify(pc.localDescription),
      signal: AbortSignal.timeout(16000),
    });
    if (res.status === 401) throw Error("Проверьте ключ ноутбука");
    if (!res.ok)
      throw Error("Ноутбук не отвечает. Проверьте, запущен ли Snapath.");
    await pc.setRemoteDescription(await res.json());
    async function waitFor(test, seconds, message) {
      const until = Date.now() + seconds * 1000;
      while (!test()) {
        if (
          receipt === "error" ||
          dc.readyState === "closed" ||
          Date.now() > until
        )
          throw Error(message);
        await sleep(20);
      }
    }
    await waitFor(
      () => dc.readyState === "open",
      15,
      "Нет прямого соединения. Проверьте Wi-Fi и разрешение локальной сети.",
    );
    let sent = 0;
    for (const f of files) {
      dc.send(JSON.stringify({ name: f.name, size: f.size }));
      for (let i = 0; i < f.size; i += 16384) {
        await waitFor(
          () => dc.bufferedAmount < 524288,
          30,
          "Передача прервана",
        );
        const chunk = await f.slice(i, i + 16384).arrayBuffer();
        dc.send(chunk);
        sent += chunk.byteLength;
        progress.value = sent / total;
        statusLine.textContent =
          "Отправка · " + Math.floor(progress.value * 100) + "%";
      }
    }
    dc.send('{"end":true}');
    await waitFor(
      () => !!receipt,
      40,
      "Нет подтверждения. Проверьте папку перед повтором.",
    );
    if (!["ok", "saved"].includes(receipt))
      throw Error("Ноутбук не смог сохранить файлы");
    return receipt;
  } finally {
    pc.close();
  }
}
$("#send").onclick = async () => {
  if (!localStorage.phone) return dialog.showModal();
  const total = files.reduce((sum, f) => sum + f.size, 0);
  if (files.length > 100 || total > 2147483648) {
    statusLine.textContent = "Максимум 100 файлов и 2 ГиБ за раз";
    return;
  }
  busy = true;
  render();
  progress.hidden = false;
  progress.value = 0;
  statusLine.textContent = "Соединяюсь с ноутбуком…";
  try {
    const result = await transfer(total);
    statusLine.textContent =
      result === "ok"
        ? "Готово · Пути в буфере обмена"
        : "Сохранено, но буфер обмена недоступен";
    files = [];
  } catch (e) {
    statusLine.textContent =
      e.name === "Error" ? e.message : "Не удалось отправить. Проверьте связь.";
  } finally {
    busy = false;
    progress.hidden = true;
    render();
  }
};
if ("serviceWorker" in navigator) navigator.serviceWorker.register("/sw.js");
