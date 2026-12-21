use boxddd::{
    Capsule, ContactGeom, Foundation, NonlinearMotion, Quat, ShapeProxy, Sphere, Transform, Vec3,
    VoxelData, VoxelDef, get_nonlinear_transform, shape_cast_nonlinear_pair, shape_contact,
    unpack_voxel_hit, voxel_cast_nonlinear,
};

fn rot_y(radians: f32) -> Quat {
    let half = 0.5 * radians;
    Quat::new(Vec3::new(0.0, half.sin(), 0.0), half.cos())
}

fn rotate_vec(q: Quat, v: Vec3) -> Vec3 {
    let t = Vec3::new(
        2.0 * (q.v.y * v.z - q.v.z * v.y),
        2.0 * (q.v.z * v.x - q.v.x * v.z),
        2.0 * (q.v.x * v.y - q.v.y * v.x),
    );
    Vec3::new(
        v.x + q.s * t.x + (q.v.y * t.z - q.v.z * t.y),
        v.y + q.s * t.y + (q.v.z * t.x - q.v.x * t.z),
        v.z + q.s * t.z + (q.v.x * t.y - q.v.y * t.x),
    )
}

#[test]
fn nonlinear_transform_rotates_around_pivot() {
    let _f = Foundation::initialize_default().expect("foundation");
    let angle = 120.0_f32.to_radians();
    let motion = NonlinearMotion {
        start: Transform::new(Vec3::new(1.0, 0.0, 0.0), Quat::IDENTITY),
        local_center: Vec3::new(-1.0, 0.0, 0.0),
        linear_velocity: Vec3::new(0.0, 2.0, 0.0),
        angular_velocity: Vec3::new(0.0, angle, 0.0),
    };
    let xf = get_nonlinear_transform(motion, 1.0).expect("transform");
    // Pivot sits at world (0,0,0), moves to (0,2,0); local point (-1,0,0) must land on (0,2,0).
    let r = rotate_vec(xf.q, motion.local_center);
    let p_pivot = Vec3::new(xf.p.x + r.x, xf.p.y + r.y, xf.p.z + r.z);
    assert!(p_pivot.x.abs() < 1e-4);
    assert!((p_pivot.y - 2.0).abs() < 1e-4);
    assert!(p_pivot.z.abs() < 1e-4);
}

#[test]
fn nonlinear_cast_catches_mid_arc_graze_and_respects_stop_at_penetration() {
    let _f = Foundation::initialize_default().expect("foundation");
    let rad = 120.0_f32.to_radians();
    let blade = ShapeProxy::new(
        vec![Vec3::new(0.45, 0.0, 0.0), Vec3::new(0.90, 0.0, 0.0)],
        0.015,
    )
    .expect("blade");
    let blade_motion = NonlinearMotion {
        start: Transform::new(Vec3::ZERO, rot_y(-0.5 * rad)),
        local_center: Vec3::ZERO,
        linear_velocity: Vec3::ZERO,
        angular_velocity: Vec3::new(0.0, rad, 0.0),
    };

    // Post centered at (0.85, 0, 0) missed at both t=0 and t=1, hit mid-arc.
    let post = ShapeProxy::new(
        vec![
            Vec3::new(-0.05, -0.2, -0.05),
            Vec3::new(0.05, -0.2, -0.05),
            Vec3::new(-0.05, 0.2, -0.05),
            Vec3::new(0.05, 0.2, -0.05),
            Vec3::new(-0.05, -0.2, 0.05),
            Vec3::new(0.05, -0.2, 0.05),
            Vec3::new(-0.05, 0.2, 0.05),
            Vec3::new(0.05, 0.2, 0.05),
        ],
        0.0,
    )
    .expect("post");
    let post_motion = NonlinearMotion::stationary(Transform::new(
        Vec3::new(0.85, 0.0, 0.0),
        Quat::IDENTITY,
    ));
    let out = shape_cast_nonlinear_pair(
        &post,
        post_motion,
        &blade,
        blade_motion,
        1.0,
        0.0,
        false,
    )
    .expect("pair cast");
    assert!(out.hit);
    assert!(out.fraction > 0.30 && out.fraction < 0.55);

    // Same mid-arc graze against a 1-cell voxel post.
    let mut def = VoxelDef::new(16, 8, 8, 0.1);
    def.origin = Vec3::new(0.0, -0.4, -0.4);
    let mut vox = VoxelData::new(&def).expect("voxel");
    vox.fill_box([8, 2, 4], [9, 6, 5], true).expect("fill post");
    let v_out = voxel_cast_nonlinear(
        &vox,
        NonlinearMotion::stationary(Transform::IDENTITY),
        &blade,
        blade_motion,
        1.0,
        0.0,
        false,
    )
    .expect("voxel cast");
    assert!(v_out.hit);
    let hit = unpack_voxel_hit(&vox, v_out.triangle_index).expect("hit cell");
    assert_eq!((hit.x, hit.z), (8, 4));

    // Tangential slide on flat multi-brick floor overlap misses when stop_at_penetration=false, hits when diving.
    let flat_def = VoxelDef::new(32, 8, 16, 0.1);
    let mut flat = VoxelData::new(&flat_def).expect("flat floor");
    flat.fill_box([0, 0, 0], [32, 2, 16], true).expect("fill floor");
    let ball = ShapeProxy::sphere(0.05).expect("ball");
    let slide = NonlinearMotion {
        start: Transform::new(Vec3::new(0.2, 0.23, 0.8), Quat::IDENTITY),
        local_center: Vec3::ZERO,
        linear_velocity: Vec3::new(2.5, 0.0, 0.0),
        angular_velocity: Vec3::ZERO,
    };
    let s_out = voxel_cast_nonlinear(
        &flat,
        NonlinearMotion::stationary(Transform::IDENTITY),
        &ball,
        slide,
        1.0,
        0.0,
        false,
    )
    .expect("slide");
    assert!(!s_out.hit);

    let dive = NonlinearMotion {
        linear_velocity: Vec3::new(0.0, -1.0, 0.0),
        ..slide
    };
    let d_out = voxel_cast_nonlinear(
        &flat,
        NonlinearMotion::stationary(Transform::IDENTITY),
        &ball,
        dive,
        1.0,
        0.0,
        false,
    )
    .expect("dive");
    assert!(d_out.hit && d_out.fraction == 0.0 && d_out.normal_a.y > 0.99);

    // Invalid inputs rejected cleanly.
    assert!(
        voxel_cast_nonlinear(
            &flat,
            NonlinearMotion::stationary(Transform::IDENTITY),
            &ball,
            dive,
            -0.1,
            0.0,
            false,
        )
        .is_err()
    );
}

#[test]
fn shape_contact_handles_deep_plate_and_voxel_parity() {
    let _f = Foundation::initialize_default().expect("foundation");
    let plate = ContactGeom::Box {
        half: Vec3::new(0.5, 0.0, 0.5),
        radius: 0.0,
    };
    let sphere = Sphere::new(Vec3::ZERO, 0.05);
    let out = shape_contact(
        plate,
        Transform::IDENTITY,
        ContactGeom::Sphere(&sphere),
        Transform::new(Vec3::new(0.0, 0.03, 0.0), Quat::IDENTITY),
        0.0,
    )
    .expect("plate contact");
    assert!(out.hit && out.distance < -0.018 && out.normal_a.y > 0.99);

    let box_a = ContactGeom::Box {
        half: Vec3::new(0.2, 0.2, 0.2),
        radius: 0.0,
    };
    let deep = shape_contact(
        box_a,
        Transform::IDENTITY,
        box_a,
        Transform::new(Vec3::new(0.34, 0.0, 0.0), Quat::IDENTITY),
        0.0,
    )
    .expect("deep box");
    assert!(deep.hit && (deep.distance + 0.06).abs() < 1e-3 && deep.normal_a.x > 0.99);

    let def = VoxelDef::new(16, 16, 16, 0.1);
    let mut vox = VoxelData::new(&def).expect("voxel");
    vox.fill_box([0, 7, 0], [16, 8, 16], true).expect("fill floor");
    let cap = Capsule::new(Vec3::new(-0.2, 0.0, 0.0), Vec3::new(0.2, 0.0, 0.0), 0.02);
    let cap_xf = Transform::new(Vec3::new(0.8, 0.79, 0.8), Quat::IDENTITY);
    let vc = shape_contact(
        ContactGeom::Voxel(&vox),
        Transform::IDENTITY,
        ContactGeom::Capsule(&cap),
        cap_xf,
        0.0,
    )
    .expect("voxel-capsule");
    let cv = shape_contact(
        ContactGeom::Capsule(&cap),
        cap_xf,
        ContactGeom::Voxel(&vox),
        Transform::IDENTITY,
        0.0,
    )
    .expect("capsule-voxel");
    assert!(vc.hit && vc.normal_a.y > 0.99 && vc.distance < -0.028);
    assert!(cv.hit && cv.normal_a.y < -0.99 && (cv.distance - vc.distance).abs() < 1e-4);
}
