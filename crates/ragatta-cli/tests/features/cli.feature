Feature: ragatta-cli renders photos with a warm renderer
  All captures use llvmpipe (--software) so results are byte-identical anywhere.

  Scenario: The same camera twice gives byte-identical photos
    Given the example scene
    When I take a pbr photo of CUT-02 at 85mm twice
    Then both photos have the same sha256
    And moving the camera gives a different sha256

  Scenario: cuts renders every cut and anchor in one run
    Given the example scene where CUT-02 ends on a different camera than it starts
    When I run cuts for the pbr pass at 320x180
    Then 4 images are written: CUT-01 and CUT-02, each start and end
    And the CUT-02 start and end images differ
    And each CUT-02 image equals a cold single photo of the same anchor

  Scenario: batch matches single photos
    Given the example scene
    When I run a batch of a pbr photo and a mask photo of CUT-02
    Then the batch prints 2 results
    And the pbr result equals a cold single photo

  Scenario: A cut id cannot escape the output directory
    Given the example scene where CUT-02 is named "../escaped"
    When I run cuts for the pbr pass at 320x180
    Then the command fails with "single file name component"
    And nothing is written outside the output directory
