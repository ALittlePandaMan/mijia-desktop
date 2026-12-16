/** Include prereleases of eligible SemVer cores. Ignore build metadata. */
export function feedbackGuideVersionEligible(version: string | undefined): boolean {
  const match = /^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(?:-([0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*))?(?:\+[0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*)?$/u.exec(version ?? '');
  if (!match || match[0] !== version || match[4]?.split('.').some(part => /^0\d+$/.test(part))) return false;
  return match[1] !== '0' || Number(match[2]) > 1 || (match[2] === '1' && Number(match[3]) >= 7);
}

export type GuideStep = 0 | 1 | 2 | 3;
export const GUIDE_SCREENS = ['home', 'accountMenu', 'settings', 'about'] as const;
export interface GuideContext {
  version?: string;
  login?: number;
  updateCleared: boolean;
  foreground: boolean;
  screen: typeof GUIDE_SCREENS[number] | 'busy';
}

export class FeedbackGuideState {
  completed?: boolean;
  active?: { step: GuideStep; login: number };
  private interruptedLogin?: number;

  read(completed: boolean): void {
    if (this.completed !== true) this.completed = completed;
  }

  canStart(context: GuideContext): boolean {
    return !this.active && this.completed === false && context.login !== undefined
      && context.login !== this.interruptedLogin && context.updateCleared && context.foreground
      && context.screen === 'home' && feedbackGuideVersionEligible(context.version);
  }

  start(context: GuideContext): boolean {
    if (!this.canStart(context) || context.login === undefined) return false;
    this.active = { step: 0, login: context.login };
    return true;
  }

  current(context: GuideContext): boolean {
    const active = this.active;
    return !!active && active.login === context.login && context.updateCleared && context.foreground
      && context.screen === GUIDE_SCREENS[active.step];
  }

  advance(): void {
    if (this.active && this.active.step < 3) this.active.step = (this.active.step + 1) as GuideStep;
  }

  interrupt(): void {
    if (this.active) this.interruptedLogin = this.active.login;
    this.active = undefined;
  }

  complete(): boolean {
    const first = this.completed !== true;
    this.completed = true;
    this.active = undefined;
    return first;
  }
}
