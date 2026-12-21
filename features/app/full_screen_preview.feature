@phase-6 @wp-78
Feature: Full-screen asset preview
  As a game developer judging whether an asset fits my game
  I want to look at it as large as my screen allows, closer than the detail panel permits
  So that I can check details, seams and pixels before I import it

  Background:
    Given the app is open on a catalog with images and models
    And an asset is selected

  @smoke
  Scenario: The preview opens over the whole window and closes again
    When the developer opens the full-screen preview
    Then the asset fills the window with its name and pack shown
    And closing the preview returns to the gallery with the same selection

  Scenario: The preview steps through the current results
    Given the developer is viewing the full-screen preview
    When the developer moves to the next asset
    Then the next asset in the gallery's order is shown

  Rule: Two-dimensional assets can be inspected closely

    Scenario: An image can be zoomed until single pixels are distinct
      Given the developer is viewing an image in the full-screen preview
      When the developer zooms in as far as allowed
      Then each pixel of the image is shown as a distinct square
      And the pixel grid can be shown

    Scenario: The colour under the pointer is shown and can be copied
      Given the developer is viewing an image in the full-screen preview
      When the developer points at a pixel
      Then its position and colour are shown
      And clicking copies the colour

    # Deferred (issue 37): the preview uses the largest existing view size.
    @wip
    Scenario: A vector drawing stays sharp when zoomed in
      Given the developer is viewing a vector drawing in the full-screen preview
      When the developer zooms in beyond the detail panel's sharpest view
      Then a sharper rendering replaces the enlarged one

    Scenario: The view can be flipped and rotated without changing the file
      Given the developer is viewing an image in the full-screen preview
      When the developer flips and rotates the view
      Then the image is shown flipped and rotated
      And the asset's file is unchanged

  Rule: Models can be inspected from every side

    Scenario: A model can be seen from preset sides
      Given the developer is viewing a model in the full-screen preview
      When the developer chooses the top view
      Then the model is shown from above

    Scenario: The developer can get close to a model without it being cut away
      Given the developer is viewing a model in the full-screen preview
      When the developer zooms in on a small detail
      Then the detail stays visible

    Scenario: A model's size is shown in its own units
      Given the developer is viewing a model in the full-screen preview
      When the developer shows the model's bounds
      Then the model's width, height and depth are shown

    Scenario: A model can be shown without its textures
      Given the developer is viewing a textured model in the full-screen preview
      When the developer switches to plain shading
      Then the model is shown in one neutral colour

    Scenario: A snapshot of the view can be copied
      Given the developer is viewing a model in the full-screen preview
      When the developer copies a snapshot
      Then the current view is placed on the clipboard as a picture

  Scenario: Only one live 3D view runs at a time
    Given the developer is viewing a model in the full-screen preview
    Then the detail panel does not run its own 3D view of the asset
