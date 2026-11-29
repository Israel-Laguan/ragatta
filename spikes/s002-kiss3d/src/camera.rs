//! Fixed photo camera: exact aspect ratio, roll, vertical FOV from the optical model.
//! (`FirstPersonCamera3d` takes its aspect from a window resize event that offscreen never sends.)

use kiss3d::glamx::glam::camera::rh::proj::opengl;
use kiss3d::glamx::Mat4;
use kiss3d::prelude::*;
use ragatta_core::CameraDef;

pub struct PhotoCamera {
    eye: Vec3,
    view: Pose3,
    proj: Mat4,
    clip: (f32, f32),
}

impl PhotoCamera {
    pub fn new(c: &CameraDef, width: u32, height: u32) -> Self {
        let eye = Vec3::from(c.pos);
        let at = Vec3::from(c.target);
        let fwd = (at - eye).normalize();
        // Roll: rotate world-up around the view axis (matches Bevy's rotate_local_z(-roll) up to sign convention).
        let up = Quat::from_axis_angle(fwd, c.roll_deg.to_radians()) * Vec3::Y;
        let clip = (0.05, 500.0);
        Self {
            eye,
            view: Pose3::look_at_rh(eye, at, up),
            proj: opengl::perspective(c.vertical_fov_rad(), width as f32 / height as f32, clip.0, clip.1),
            clip,
        }
    }
}

impl Camera3d for PhotoCamera {
    fn clip_planes(&self) -> (f32, f32) {
        self.clip
    }
    fn view_transform(&self) -> Pose3 {
        self.view
    }
    fn eye(&self) -> Vec3 {
        self.eye
    }
    fn handle_event(&mut self, _: &Canvas, _: &WindowEvent) {}
    fn view_transform_pair(&self, _pass: usize) -> (Pose3, Mat4) {
        (self.view, self.proj)
    }
    fn transformation(&self) -> Mat4 {
        self.proj * self.view.to_mat4()
    }
    fn inverse_transformation(&self) -> Mat4 {
        self.transformation().inverse()
    }
    fn update(&mut self, _: &Canvas) {}
}
