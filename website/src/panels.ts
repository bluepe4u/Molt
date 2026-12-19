/** Show one of the pre-rendered panels and keep the pressed state in sync. */
export function setupPanels(selector: string, initial = 0) {
  const group = document.querySelector<HTMLElement>(selector)!;
  const buttons = group.querySelectorAll('button');
  function select(index: number) {
    buttons.forEach((button, i) => {
      button.setAttribute('aria-pressed', String(i === index));
      document.getElementById(button.getAttribute('aria-controls')!)!.hidden = i !== index;
    });
  }
  group.hidden = false;
  buttons.forEach((button, i) => button.onclick = () => select(i));
  select(initial);
}
