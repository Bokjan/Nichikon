import { act, fireEvent, render, screen } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { PLOT } from './geometry';
import { Probe } from './Probe';
import { LONG_PRESS_MS, WHEEL_END_MS } from './useGestures';
import { useZoom } from './useZoom';

beforeEach(() => {
  vi.useFakeTimers();
});

const LENGTH = 1440;

interface ChartsProps {
  period: string;
  step: number;
  last: number;
}

/** A day in which a pixel is a minute as long as all of it is visible. */
function Charts({ period, step, last }: ChartsProps) {
  const zoom = useZoom(period);
  const { from, to } = zoom.span ?? { from: 0, to: LENGTH };
  return (
    <>
      <output>{zoom.span ? `${Math.round(from)}～${Math.round(to)}` : 'all'}</output>
      <p data-testid="state">{zoom.isMoving ? 'moving' : 'settled'}</p>
      <Probe
        label="時刻"
        length={LENGTH}
        view={{ from, to }}
        zoom={zoom}
        stepMinutes={step}
        first={0}
        last={last}
        bottom={1.5}
        describe={(index) => `値 ${index}`}
        readout={(index) => `読み ${index}`}
        spanText={({ from, to }) => `範囲 ${from}～${to}`}
      >
        {() => null}
      </Probe>
      <dialog>
        <button type="button">閉じる</button>
      </dialog>
    </>
  );
}

function show(change: Partial<ChartsProps> = {}) {
  const props = { period: 'today', step: 1, last: LENGTH, ...change };
  const { rerender } = render(<Charts {...props} />);
  const surface = screen.getByRole('slider');
  vi.spyOn(surface, 'getBoundingClientRect').mockReturnValue({
    left: 0,
    width: LENGTH + (PLOT.left + PLOT.right) * 16,
  } as DOMRect);
  surface.setPointerCapture = vi.fn();
  return {
    surface,
    update: (change: Partial<ChartsProps>) => rerender(<Charts {...props} {...change} />),
  };
}

const view = () => screen.getByRole('status').textContent;
const isMoving = () => screen.getByTestId('state').textContent === 'moving';
const reading = () => screen.queryByText(/^読み/)?.textContent ?? null;
const marked = () => screen.queryByText(/^範囲/)?.textContent ?? null;
const band = () => document.querySelector('[data-kind]')?.getAttribute('data-kind') ?? null;
const pass = (ms: number) => act(() => vi.advanceTimersByTime(ms));
const x = (minute: number) => minute + PLOT.left * 16;

type Name = 'pointerDown' | 'pointerMove' | 'pointerUp' | 'pointerCancel' | 'pointerLeave';
const surface = () => screen.getByRole('slider');

const mouse = (name: Name, at: number, change = {}) =>
  fireEvent[name](surface(), {
    ...{ pointerType: 'mouse', pointerId: 1, isPrimary: true, clientX: x(at), clientY: 100 },
    buttons: name === 'pointerDown' || name === 'pointerMove' ? 1 : 0,
    ...change,
  });
const drag = (from: number, to: number) => {
  mouse('pointerDown', from);
  mouse('pointerMove', (from + to) / 2);
  mouse('pointerMove', to);
};

const finger = (name: Name, id: number, at: number, y = 100) =>
  fireEvent[name](surface(), {
    ...{ pointerType: 'touch', pointerId: id, isPrimary: id === 1, clientX: x(at), clientY: y },
  });
/** Two fingers from two minutes to two others. They stay down. */
const pinch = (from: [number, number], to: [number, number]) => {
  finger('pointerDown', 1, from[0]);
  finger('pointerDown', 2, from[1]);
  finger('pointerMove', 1, to[0]);
  finger('pointerMove', 2, to[1]);
};
const release = (...ids: number[]) => {
  for (const id of ids) finger('pointerUp', id, 0);
};
/** From 360 to 1080, half of the day. */
const zoomIn = () => {
  pinch([540, 900], [360, 1080]);
  release(1, 2);
};

const key = (key: string, target: Element | Document = surface(), change = {}) =>
  fireEvent.keyDown(target, { key, ...change });

const wheel = (deltaY: number, at: number, change = {}) => {
  const event = new WheelEvent('wheel', {
    ...{ deltaY, clientX: x(at), ctrlKey: true, bubbles: true, cancelable: true },
    ...change,
  });
  act(() => void surface().dispatchEvent(event));
  return event;
};

describe('the mouse', () => {
  it('marks a span, and shows it when the button is released', () => {
    show();
    drag(680, 785);
    expect([view(), band(), marked()]).toEqual(['all', 'selection', '範囲 680～785']);
    // The values would be in the way.
    expect(reading()).toBeNull();
    mouse('pointerUp', 785);
    expect([view(), isMoving(), band()]).toEqual(['680～785', false, null]);
  });

  it('can go backwards, and deeper from there', () => {
    show();
    drag(960, 240);
    mouse('pointerUp', 240);
    expect(view()).toBe('240～960');
    // Now half a minute is a pixel.
    drag(480, 960);
    mouse('pointerUp', 960);
    expect(view()).toBe('480～720');
  });

  it('reads values as before when it is clicked, and when it moves without a button', () => {
    show();
    mouse('pointerDown', 300);
    expect(reading()).toBe('読み 300');
    mouse('pointerMove', 303);
    expect([reading(), band()]).toEqual(['読み 303', null]);
    mouse('pointerUp', 303);
    fireEvent.lostPointerCapture(surface(), { pointerId: 1, pointerType: 'mouse' });
    expect([reading(), view()]).toEqual(['読み 303', 'all']);
    mouse('pointerMove', 400, { buttons: 0 });
    expect([reading(), view()]).toEqual(['読み 400', 'all']);
  });

  it('does nothing with a span that is too short to see anything', () => {
    show();
    drag(600, 614);
    expect([band(), marked()]).toEqual(['short', null]);
    mouse('pointerUp', 614);
    expect([view(), band()]).toEqual(['all', null]);
    drag(600, 615);
    mouse('pointerUp', 615);
    expect(view()).toBe('600～615');
  });

  it('needs a longer span where the values are farther apart', () => {
    show({ step: 60 });
    drag(600, 900);
    mouse('pointerUp', 900);
    expect(view()).toBe('all');
    drag(600, 960);
    mouse('pointerUp', 960);
    expect(view()).toBe('600～960');
  });

  it('can leave the charts, up to their edge', () => {
    const { surface } = show();
    mouse('pointerDown', 1200);
    expect(surface.setPointerCapture).toHaveBeenCalledWith(1);
    mouse('pointerMove', 1300);
    mouse('pointerLeave', 1500);
    mouse('pointerMove', 1600);
    expect(marked()).toBe('範囲 1200～1440');
    mouse('pointerUp', 1600);
    expect(view()).toBe('1200～1440');
  });

  it.each(['pointerCancel', 'lostPointerCapture'] as const)('forgets the span after %s', (name) => {
    show();
    drag(300, 600);
    fireEvent[name](surface(), { pointerId: 1, pointerType: 'mouse' });
    expect(band()).toBeNull();
    mouse('pointerUp', 600);
    expect(view()).toBe('all');
  });

  it('forgets the span if the button was released where nobody could tell', () => {
    show();
    drag(300, 600);
    mouse('pointerMove', 700, { buttons: 0 });
    expect(band()).toBeNull();
    mouse('pointerDown', 710, { button: 2, buttons: 2 });
    mouse('pointerMove', 900, { buttons: 2 });
    expect([band(), view()]).toEqual([null, 'all']);
  });

  it('opens a menu with Ctrl on a Mac, and does not mark anything', () => {
    show();
    mouse('pointerDown', 300, { ctrlKey: true });
    mouse('pointerMove', 600, { ctrlKey: true });
    expect([band(), reading()]).toEqual([null, '読み 600']);
  });

  it('gives up with Escape, and only then goes back to the whole', () => {
    show();
    drag(240, 960);
    mouse('pointerUp', 960);
    drag(300, 600);
    key('Escape', document);
    expect([band(), view()]).toEqual([null, '240～960']);
    mouse('pointerUp', 600);
    expect(view()).toBe('240～960');
    // That one was for the dialog.
    key('Escape', screen.getByText('閉じる'));
    expect(view()).toBe('240～960');
    key('Escape', document);
    expect(view()).toBe('all');
  });
});

describe('fingers', () => {
  it('zoom at the place between them, and move it along', () => {
    show();
    pinch([540, 900], [360, 1080]);
    expect([view(), isMoving(), reading()]).toEqual(['360～1080', true, null]);
    // Both to the right by 100 pixels, each of which is half a minute now.
    finger('pointerMove', 1, 460);
    finger('pointerMove', 2, 1180);
    expect(view()).toBe('310～1030');
    release(1);
    expect(isMoving()).toBe(true);
    release(2);
    expect([view(), isMoving()]).toEqual(['310～1030', false]);
  });

  it('zoom as well when they are above each other', () => {
    show();
    finger('pointerDown', 1, 720, 100);
    finger('pointerDown', 2, 720, 200);
    finger('pointerMove', 2, 720, 300);
    expect(view()).toBe('360～1080');
  });

  it('show the values without a zoom, and stop when a second one comes', () => {
    show();
    finger('pointerDown', 1, 500);
    expect(reading()).toBe('読み 500');
    finger('pointerMove', 1, 520);
    expect(reading()).toBe('読み 520');
    finger('pointerDown', 2, 900);
    expect(reading()).toBeNull();
    finger('pointerMove', 1, 530);
    expect(reading()).toBeNull();
  });

  it('move what is visible with one of them once it is zoomed', () => {
    show();
    zoomIn();
    finger('pointerDown', 1, 800);
    finger('pointerMove', 1, 780);
    // It has only just become clear what this is. Nothing jumps.
    expect(view()).toBe('360～1080');
    finger('pointerMove', 1, 580);
    expect([view(), isMoving(), reading()]).toEqual(['460～1180', true, null]);
    finger('pointerMove', 1, -900);
    expect(view()).toBe('720～1440');
    release(1);
    expect([view(), isMoving()]).toEqual(['720～1440', false]);
    pass(LONG_PRESS_MS);
    expect(reading()).toBeNull();
  });

  it('show the values when one of them is pressed long on zoomed charts', () => {
    show();
    zoomIn();
    finger('pointerDown', 1, 720);
    finger('pointerMove', 1, 725);
    pass(LONG_PRESS_MS - 1);
    expect(reading()).toBeNull();
    pass(1);
    expect(reading()).toBe('読み 720');
    finger('pointerMove', 1, 920);
    expect([reading(), view()]).toEqual(['読み 820', '360～1080']);
  });

  it('leave everything as it is when one scrolls the page', () => {
    show();
    zoomIn();
    finger('pointerDown', 1, 720, 100);
    finger('pointerMove', 1, 722, 130);
    finger('pointerCancel', 1, 722, 130);
    pass(LONG_PRESS_MS);
    expect([view(), isMoving(), reading()]).toEqual(['360～1080', false, null]);
    // Also if the browser does not say so.
    finger('pointerDown', 1, 720, 100);
    finger('pointerMove', 1, 722, 130);
    pass(LONG_PRESS_MS);
    expect(reading()).toBeNull();
  });

  it('go on when the second one goes and comes back', () => {
    show();
    pinch([540, 900], [360, 1080]);
    release(2);
    expect([view(), isMoving()]).toEqual(['360～1080', true]);
    // The other one holds what is below it.
    finger('pointerMove', 1, 460);
    expect(view()).toBe('310～1030');
    finger('pointerDown', 3, 860);
    expect(view()).toBe('310～1030');
    finger('pointerMove', 3, 1260);
    expect(view()).toBe('425～785');
    release(1, 3);
    expect([view(), isMoving()]).toEqual(['425～785', false]);
  });

  it('settle where they are if the browser takes them', () => {
    show();
    pinch([540, 900], [360, 1080]);
    finger('pointerCancel', 1, 360);
    finger('pointerCancel', 2, 1080);
    expect([view(), isMoving()]).toEqual(['360～1080', false]);
  });

  it('return to the whole when they come together', () => {
    show();
    zoomIn();
    pinch([360, 1080], [540, 900]);
    expect(view()).toBe('all');
    release(1, 2);
    expect([view(), isMoving()]).toEqual(['all', false]);
  });

  it('do not count one whose end has been missed', () => {
    show();
    finger('pointerDown', 1, 500);
    // The first of all that are on the screen. So the other one is not there any more.
    fireEvent.pointerDown(surface(), {
      ...{ pointerType: 'touch', pointerId: 7, isPrimary: true, clientX: x(700), clientY: 100 },
    });
    expect(reading()).toBe('読み 700');
  });

  it('keep the browser from scrolling only while they zoom or move the charts', () => {
    show();
    const isTaken = (count: number) => {
      const event = new Event('touchmove', { bubbles: true, cancelable: true });
      Object.assign(event, { targetTouches: new Array(count).fill({}) });
      surface().dispatchEvent(event);
      return event.defaultPrevented;
    };
    expect([isTaken(1), isTaken(2)]).toEqual([false, true]);
    zoomIn();
    finger('pointerDown', 1, 720);
    expect(isTaken(1)).toBe(false);
    finger('pointerMove', 1, 760);
    expect(isTaken(1)).toBe(true);
  });
});

describe('a trackpad', () => {
  it('zooms at the pointer, and settles when it stops', () => {
    show();
    mouse('pointerMove', 360, { buttons: 0 });
    const event = wheel(-50, 360);
    expect(event.defaultPrevented).toBe(true);
    // A quarter of it is before the pointer, as it was.
    const length = 1440 * Math.exp(-0.5);
    expect(view()).toBe(`${Math.round(360 - length / 4)}～${Math.round(360 + (length * 3) / 4)}`);
    expect([reading(), isMoving()]).toEqual(['読み 360', true]);
    pass(WHEEL_END_MS - 1);
    wheel(-10, 360);
    pass(WHEEL_END_MS - 1);
    expect(isMoving()).toBe(true);
    pass(1);
    expect(isMoving()).toBe(false);
    for (let i = 0; i < 5; i++) wheel(50, 360);
    expect(view()).toBe('all');
  });

  it('settles as well if somebody clicks at once', () => {
    show();
    wheel(-50, 720);
    mouse('pointerDown', 720);
    mouse('pointerUp', 720);
    pass(WHEEL_END_MS);
    expect(isMoving()).toBe(false);
  });

  it('adds up what comes before anything has been drawn', () => {
    show();
    act(() => {
      for (let i = 0; i < 2; i++) {
        const init = { deltaY: -50, clientX: x(720), ctrlKey: true, bubbles: true };
        surface().dispatchEvent(new WheelEvent('wheel', init));
      }
    });
    const half = (1440 * Math.exp(-1)) / 2;
    expect(view()).toBe(`${Math.round(720 - half)}～${Math.round(720 + half)}`);
  });

  it('does not jump with a wheel that has steps', () => {
    show();
    wheel(-400, 720);
    const half = (1440 * Math.exp(-0.5)) / 2;
    expect(view()).toBe(`${Math.round(720 - half)}～${Math.round(720 + half)}`);
  });

  it('leaves a plain wheel to the page', () => {
    show();
    expect(wheel(-50, 360, { ctrlKey: false }).defaultPrevented).toBe(false);
    expect(view()).toBe('all');
  });

  it('works in Safari, which has other events for it', () => {
    show();
    const stretch = (type: string, scale: number) => {
      const event = new Event(type, { bubbles: true, cancelable: true });
      Object.assign(event, { scale, clientX: x(720) });
      act(() => void surface().dispatchEvent(event));
      return event.defaultPrevented;
    };
    expect(stretch('gesturestart', 1)).toBe(true);
    stretch('gesturechange', 1.5);
    stretch('gesturechange', 2);
    expect(view()).toBe('360～1080');
    pass(WHEEL_END_MS);
    expect(isMoving()).toBe(false);
    // On an iPhone, the fingers are there as well.
    finger('pointerDown', 1, 720);
    stretch('gesturechange', 4);
    expect(view()).toBe('360～1080');
  });
});

describe('the keyboard', () => {
  it('zooms around the position, and back', () => {
    show({ last: 720 });
    key('+');
    expect([view(), reading(), isMoving()]).toEqual(['360～1080', '読み 720', false]);
    key('+');
    expect(view()).toBe('540～900');
    key('-');
    expect(view()).toBe('360～1080');
    key('0');
    expect(view()).toBe('all');
    for (let i = 0; i < 12; i++) key('+');
    expect(view()).toBe('713～728');
    key('Escape');
    expect([view(), reading()]).toEqual(['all', null]);
  });

  it('leaves the zoom of the browser alone', () => {
    show();
    for (const change of [{ ctrlKey: true }, { metaKey: true }]) {
      expect(key('+', surface(), change)).toBe(true);
    }
    expect(view()).toBe('all');
    expect(key('+')).toBe(false);
  });

  it('goes in smaller steps in a short span, and takes that along', () => {
    show({ last: 720 });
    for (let i = 0; i < 4; i++) key('+');
    expect(view()).toBe('675～765');
    key('ArrowLeft');
    expect(reading()).toBe('読み 719');
    for (let i = 0; i < 5; i++) key('PageDown');
    // A little of what is before it is visible as well.
    expect([reading(), view()]).toEqual(['読み 669', '660～750']);
    key('Home');
    expect([reading(), view()]).toEqual(['読み 0', '0～90']);
    key('End');
    expect([reading(), view()]).toEqual(['読み 720', '639～729']);
  });
});

describe('the position in zoomed charts', () => {
  it('is always one that is visible', () => {
    show({ last: 720 });
    drag(300, 600);
    mouse('pointerUp', 600);
    // The last minute that begins there.
    expect(surface().getAttribute('aria-valuenow')).toBe('599');
    mouse('pointerMove', 1440, { buttons: 0 });
    expect(reading()).toBe('読み 599');
  });

  it('is nowhere if nothing has been measured there yet', () => {
    show({ last: 200 });
    drag(300, 600);
    mouse('pointerUp', 600);
    expect(surface().getAttribute('aria-valuetext')).toBe('値 300');
    mouse('pointerMove', 700, { buttons: 0 });
    expect(reading()).toBeNull();
  });
});

describe('meanwhile', () => {
  it('new values change nothing about a gesture', () => {
    const { update } = show({ last: 700 });
    pinch([540, 900], [450, 990]);
    update({ last: 701 });
    finger('pointerMove', 1, 360);
    finger('pointerMove', 2, 1080);
    expect(view()).toBe('360～1080');
    release(1, 2);
    drag(480, 960);
    update({ last: 702 });
    expect(marked()).toBe('範囲 600～840');
    mouse('pointerUp', 960);
    expect(view()).toBe('600～840');
    update({ last: 703 });
    expect(view()).toBe('600～840');
  });

  it('coarser values leave a span as short as it is', () => {
    const { update } = show();
    drag(600, 630);
    mouse('pointerUp', 630);
    update({ step: 15 });
    finger('pointerDown', 1, 700);
    finger('pointerMove', 1, 680);
    finger('pointerMove', 1, 200);
    expect(view()).toBe('610～640');
  });

  it('another period ends the zoom and every gesture', () => {
    const { update } = show();
    zoomIn();
    pinch([360, 1080], [300, 1140]);
    update({ period: 'yesterday' });
    expect([view(), isMoving()]).toEqual(['all', false]);
    finger('pointerMove', 1, 100);
    release(1, 2);
    expect([view(), isMoving()]).toEqual(['all', false]);
    drag(300, 600);
    update({ period: 'today' });
    expect(band()).toBeNull();
    mouse('pointerUp', 600);
    expect(view()).toBe('all');
  });
});
