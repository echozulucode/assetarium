@phase-4
Feature: Asset previews
  As a game developer browsing thousands of assets
  I want to see each asset before I pick it
  So that I choose by eye instead of by file name

  Background:
    Given a catalog with an available pack

  @smoke
  Scenario: A model gets a thumbnail without opening an editor
    Given the pack has been analyzed
    When the developer asks for the thumbnail of a textured model
    Then a lit thumbnail of the model is shown with its textures

  Scenario: An agent compares candidates on one contact sheet
    Given an agent has found several candidate assets
    When the agent asks for a preview of the candidates
    Then one numbered contact sheet comes back with a legend naming each cell

  Scenario: A warm contact sheet is fast
    Given the thumbnails of the candidates already exist
    When the developer asks for a full contact sheet again
    Then the sheet is ready quickly

  Scenario: Audio and fonts get a picture too
    When the developer asks for thumbnails of a sound and a font
    Then the sound shows its waveform and the font shows sample text

  Scenario: A temporarily missing texture is not remembered as a failure
    Given a model's texture cannot be read right now
    When its thumbnail is requested
    Then a thumbnail is shown with a note that a companion is unavailable
    And the next request after the texture returns renders the full thumbnail

  Scenario: Analysis finds rigs and animation clips
    Given a pack with characters and separate animation files
    When the pack is analyzed
    Then the characters are marked rigged
    And the animation files share the characters' rig signature

  Scenario: An update that never finishes in one go can be resumed
    Given analysis is limited to a short time per run
    When the developer runs the analysis repeatedly
    Then each run makes progress and the last one completes

  @security
  Scenario: A hostile file cannot crash the previewer
    Given a pack containing deliberately malformed models, images, sounds and fonts
    When every asset is analyzed and rendered
    Then each one gets a result or an error tile
    And the program keeps running

  @security
  Scenario: Rendering never reads outside the pack's own files
    Given a model whose companion is a link pointing outside the pack
    When its thumbnail is requested
    Then the file behind the link is never read
