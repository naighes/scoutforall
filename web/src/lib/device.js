// what the visitor's device is, in the browser

// an iPhone or an iPad, also one that says it is a Mac (iPadOS 13 and later)
export const isIos = () =>
  /iPhone|iPad|iPod/.test(navigator.userAgent) ||
  (navigator.platform === 'MacIntel' && navigator.maxTouchPoints > 1);
