@phase-6 @wp-78
Feature: Context menus in the desktop app
  As a game developer working in the desktop app
  I want right-click menus that offer Assetarium's own actions everywhere
  So that the things I want are one click away and the web page's menu never appears

  Background:
    Given the app is open on a catalog with packs

  @smoke
  Scenario Outline: Right-clicking an asset anywhere offers the asset's actions
    When the developer right-clicks an asset in <place>
    Then the asset's actions are offered
    And the web page's own menu does not appear

    Examples:
      | place              |
      | the gallery        |
      | the related list   |
      | the detail panel   |
      | the preview        |

  Scenario Outline: Right-clicking a pack anywhere offers the pack's actions
    When the developer right-clicks a pack in <place>
    Then the pack's actions are offered
    And removing the pack is offered last, set apart from the others

    Examples:
      | place              |
      | the folder tree    |
      | the pack filter    |
      | the packs list     |

  Scenario: Right-clicking a folder in the tree offers the folder's actions
    When the developer right-clicks a folder inside a pack
    Then filtering to the folder, showing it in the file manager and copying its path are offered

  Scenario: Actions that need the desktop app say so in the browser preview
    Given the app runs as a web page in a browser
    When the developer right-clicks an asset
    Then showing it in the file manager is offered but disabled with the reason

  Scenario: Empty space offers no web page menu
    When the developer right-clicks an empty part of the window
    Then no menu appears

  Scenario: Text fields keep cut, copy and paste
    When the developer right-clicks the search box
    Then cut, copy, paste and select all are offered
    But the web page's own menu does not appear

  Scenario: The keyboard opens the same menu
    Given a pack is focused in the folder tree
    When the developer presses the menu key
    Then the pack's actions are offered

  Scenario: Choosing outside the menu closes it
    Given an asset's actions are offered
    When the developer clicks elsewhere
    Then the menu closes and nothing is done
