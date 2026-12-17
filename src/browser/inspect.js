(x, y) => {
    function selector(element) {
        const parts = [];
        for (let node = element; node && parts.length < 12; node = node.parentElement) {
            if (node.id && node.id.length < 160) {
                const id = '#' + CSS.escape(node.id);
                if (node.ownerDocument.querySelectorAll(id).length === 1) {
                    parts.unshift(id);
                    break;
                }
            }
            const tag = CSS.escape(node.localName);
            let index = 1;
            for (let sibling = node.previousElementSibling; sibling; sibling = sibling.previousElementSibling) {
                if (sibling.localName === node.localName) index++;
            }
            parts.unshift(tag + ':nth-of-type(' + index + ')');
        }
        return parts.join(' > ');
    }

    let element = document.elementFromPoint(x, y);
    let offsetX = 0;
    let offsetY = 0;
    const frames = [];
    while (element?.localName === 'iframe' && element.contentDocument && frames.length < 4) {
        const frame = element.getBoundingClientRect();
        const dx = frame.left + element.clientLeft;
        const dy = frame.top + element.clientTop;
        const nested = element.contentDocument.elementFromPoint(x - dx, y - dy);
        if (!nested) break;
        frames.push(selector(element));
        x -= dx;
        y -= dy;
        offsetX += dx;
        offsetY += dy;
        element = nested;
    }
    if (!element) return null;

    element = element.closest('button, a, [role="button"]') || element;
    const bounds = element.getBoundingClientRect();
    const label = element.getAttribute('aria-label') || element.getAttribute('alt');
    const text = label || (element.matches('input, textarea, select') || element.isContentEditable
        ? element.getAttribute('placeholder') : element.innerText) || '';
    const limit = (value, size) => Array.from(value).slice(0, size).join('');
    return {
        url: limit(location.href, 4096),
        selector: limit([...frames, selector(element)].join(' › '), 2048),
        text: limit(text.replace(/\s+/g, ' ').trim(), 240),
        bounds: [bounds.x + offsetX, bounds.y + offsetY, bounds.width, bounds.height]
    };
}
