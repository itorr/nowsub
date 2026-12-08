(() => {
  if (window !== window.top || location.origin !== "https://app.nowsub.invalid") return;
  const pending = new Map();
  const listeners = new Set();
  document.addEventListener("dragstart", event => event.preventDefault(), { capture: true });
  document.addEventListener("dragover", event => {
    if (!event.dataTransfer?.types.includes("Files")) return;
    event.preventDefault();
    event.dataTransfer.dropEffect = "copy";
  });
  document.addEventListener("drop", event => {
    if (!event.dataTransfer?.files.length) return;
    event.preventDefault();
    const skins = Array.from(event.dataTransfer.files).filter(file => file.name.toLowerCase().endsWith(".skin.nowsub"));
    if (skins.length) chrome.webview.postMessageWithAdditionalObjects?.("NowSub.DropSkin", skins.slice(0, 32));
  });
  let count = 0;
  chrome.webview.addEventListener("message", ({data: msg}) => {
    if (msg?.kind === "event") {
      for (const listener of listeners) listener(msg.data);
    } else if (msg?.kind === "reply") {
      const call = pending.get(msg.id);
      if (!call) return;
      pending.delete(msg.id);
      if (msg.error) call.reject(new Error(msg.error));
      else call.resolve(msg.data);
    }
  });
  const call = (method, arg = null) => new Promise((resolve, reject) => {
    const id = ++count;
    pending.set(id, {resolve, reject});
    chrome.webview.postMessage({id, method, arg});
  });
  const subscribe = (fn) => {
    if (typeof fn !== "function") throw new TypeError("listener");
    listeners.add(fn);
    return () => listeners.delete(fn);
  };
  Object.defineProperty(window, "nowsub", {value: Object.freeze({
    subscribe, getState: () => call("getState"), getFonts: () => call("getFonts"),
    setStyle: value => call("setStyle", value), setLanguage: value => call("setLanguage", value),
    getSegmentation: () => call("getSegmentation"), setSegmentation: value => call("setSegmentation", value),
    getInputs: () => call("getInputs"), setInput: value => call("setInput", value),
    chooseWelcomeInput: value => call("chooseWelcomeInput", value), finishWelcome: () => call("finishWelcome"),
    openHostEffect: kind => call("openHostEffect", kind), dragHostEffect: () => call("dragHostEffect"),
    setTranslation: value => call("setTranslation", value), copySource: () => call("copySource"),
    addSourceToEdo: () => call("addSourceToEdo"),
    selectTranslation: direction => call("selectTranslation", direction),
    installTranslation: direction => call("installTranslation", direction),
    uninstallTranslation: direction => call("uninstallTranslation", direction),
    setWindow: value => call("setWindow", value),
    getWindowGeometry: () => call("getWindowGeometry"),
    setWindowGeometry: value => call("setWindowGeometry", value),
    validateSmartRule: value => call("validateSmartRule", value),
    setSmartLaunch: value => call("setSmartLaunch", value),
    setSmartSettingsPage: value => call("setSmartSettingsPage", value),
    setCaptionGeometry: value => call("setCaptionGeometry", value),
    setSpout: enabled => call("setSpout", enabled),
    setSpoutSize: size => call("setSpoutSize", size),
    importSkin: () => call("importSkin"),
    selectSkin: id => call("selectSkin", id),
    uninstallSkin: id => call("uninstallSkin", id),
    openSkinLink: id => call("openSkinLink", id),
    openAboutLink: url => call("openAboutLink", url),
    checkUpdates: () => call("checkUpdates"),
    setAutoUpdates: enabled => call("setAutoUpdates", enabled),
    installUpdate: () => call("installUpdate"),
    openSkinLocation: id => call("openSkinLocation", id),
    skin: Object.freeze({
      get: () => call("getSkinState"),
      subscribe: fn => subscribe(event => { if (event.type === "skins") fn(event.data); }),
    }),
    openApiDocs: () => call("openApiDocs"), hideWindow: () => call("hideWindow"),
    showSettings: () => call("showSettings"), moveWindow: edge => call("moveWindow", edge)
  })});
})();
