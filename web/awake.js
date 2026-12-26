// Whether anybody can see the page. Nothing is drawn and nothing is asked for while nobody can.
// The app knows when its window is hidden or minimized; `document.hidden` alone does not always.
let visible = true;

export const setBeat = (beat) => { visible = beat?.visible !== false; };
export const awake = () => visible && !document.hidden;
