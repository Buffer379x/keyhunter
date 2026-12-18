import { test, expect } from '@playwright/test';
import type { Page } from '@playwright/test';
import { navTo, saveSettings } from './helpers';
import { clearWishlist, prepareLayout } from './layout-mocks';

// 1.5.2: Einstellungen → Spieleindex switches the comparison of editions.

const option = (page: Page) => page.getByRole('switch', { name: 'Andere Editionen beobachten und vergleichen', exact: true });

/** Saves and waits for the server's answer: the page is left at once afterwards. */
async function save(page: Page) {
  await saveSettings(page);
  await expect(page.locator('.set-save')).toHaveClass(/\bclean\b/);
}

test('the comparison of editions can be switched off and on again', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const id = await prepareLayout(page);
  const tabs = page.getByRole('tab', { name: /^Editionen/ });
  try {
    await page.goto(`/?item=${id}&tab=editionen`);
    await expect(tabs).toBeVisible();
    await expect(page.getByRole('combobox', { name: 'Edition', exact: true })).toBeVisible();
    await navTo(page, 'Spieleindex');
    await expect(option(page)).toBeChecked();
    await option(page).click();
    await save(page);
    // Off: no tab and no choice of editions; a link to the tab opens the price.
    await page.goto(`/?item=${id}&tab=editionen`);
    await expect(page.getByRole('tab', { name: 'Preis', exact: true })).toHaveAttribute('aria-selected', 'true');
    await expect(tabs).toHaveCount(0);
    await expect(page.getByRole('combobox', { name: 'Edition', exact: true })).toHaveCount(0);
    await navTo(page, 'Spieleindex');
    await option(page).click();
    await save(page);
    await page.goto(`/?item=${id}`);
    await expect(tabs).toBeVisible();
  } finally {
    // The fixture is shared: leave the switch on.
    await page.goto('/?view=settings&section=index');
    if (!(await option(page).isChecked())) {
      await option(page).click();
      await save(page);
    }
    await clearWishlist(page);
  }
});
