import { describe, expect, it } from 'vitest';
import { FeedbackGuideState, GUIDE_SCREENS, feedbackGuideVersionEligible, type GuideContext } from './feedback-guide-state';

const home: GuideContext = { version: '0.1.7', login: 0, updateCleared: true, foreground: true, screen: 'home' };

describe('feedback guide eligibility', () => {
  it.each(['0.1.7', '0.1.7-rc.1', '0.1.7+build.007', '0.1.8', '0.1.10', '0.2.0', '1.0.0'])('accepts %s', version => {
    expect(feedbackGuideVersionEligible(version)).toBe(true);
  });
  it.each(['0.1.6', '0.1.6-rc.1', '0.0.99', '', 'v1.0.0', '0.01.7', '0.1.7\n', '0.1.7-rc.01', '0.1.7-', '0.1.7+'])('rejects %s', version => {
    expect(feedbackGuideVersionEligible(version)).toBe(false);
  });
  it('requires a completed read, an eligible signed-in home, and a cleared update dialog', () => {
    const guide = new FeedbackGuideState();
    expect(guide.canStart(home)).toBe(false);
    guide.read(false);
    for (const busy of [{ login: undefined }, { version: undefined }, { screen: 'settings' }, { screen: 'busy' },
      { screen: 'accountMenu' }, { foreground: false }, { updateCleared: false }] as const) {
      expect(guide.canStart({ ...home, ...busy })).toBe(false);
    }
    expect(guide.start(home)).toBe(true);
    expect(guide.start(home)).toBe(false);
    for (const [step, screen] of GUIDE_SCREENS.entries()) {
      expect(guide.active?.step).toBe(step);
      expect(guide.current({ ...home, screen })).toBe(true);
      expect(guide.current({ ...home, screen: 'busy' })).toBe(false);
      guide.advance();
    }
    expect(guide.active?.step).toBe(3);
  });
  it('records a manual opening before the read completes and suppresses future versions and logins', () => {
    const guide = new FeedbackGuideState();
    expect(guide.complete()).toBe(true);
    guide.read(false);
    expect(guide.complete()).toBe(false);
    expect(guide.canStart({ ...home, version: '1.0.0', login: 2 })).toBe(false);
  });
  it('suppresses a passive interruption only for the interrupted login', () => {
    const guide = new FeedbackGuideState();
    guide.read(false);
    guide.start(home);
    guide.advance();
    expect(guide.current({ ...home, login: 2, screen: 'accountMenu' })).toBe(false);
    guide.interrupt();
    expect(guide.completed).toBe(false);
    expect(guide.canStart(home)).toBe(false);
    expect(guide.start({ ...home, login: 2 })).toBe(true);
    expect(guide.active?.step).toBe(0);
  });
})
