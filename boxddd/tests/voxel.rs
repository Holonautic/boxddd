use boxddd::{
    BodyType, BoxHull, Foundation, Pos, RayCastInput, ShapeCastInput, ShapeProxy, ShapeType,
    Transform, Vec3, VoxelBox, VoxelData, VoxelDef, VoxelEdit, compute_voxel_aabb,
    compute_voxel_mass, overlap_voxel, pack_voxel_hit, ray_cast_voxel, shape_cast_voxel,
    unpack_voxel_hit,
};

fn send_check<T: Send>() {}

#[test]
fn voxel_data_is_send_and_supports_halo_edits_clone_mass_and_queries() {
    send_check::<VoxelData>();

    let foundation = Foundation::initialize_default().expect("init foundation");
    let def = VoxelDef::new(16, 16, 16, 0.1).with_origin([0.0, 0.0, 0.0]);
    let mut data = VoxelData::new(&def).expect("create voxel data");
    data.fill_box([0, 0, 0], [16, 4, 16], true)
        .expect("fill floor");
    data.set_cells(&[
        VoxelEdit::new(-1, 3, 5, true, 0),
        VoxelEdit::new(16, 3, 5, true, 0),
    ])
    .expect("halo edits");

    assert_eq!(data.solid_cell_count(), 16 * 4 * 16);
    assert!(data.get_cell(-1, 3, 5));
    assert!(data.get_cell(16, 3, 5));
    assert_eq!(data.exposed_faces(0, 3, 5) & 0x02, 0);
    assert_eq!(data.exposed_faces(15, 3, 5) & 0x01, 0);
    assert_eq!(data.exposed_faces(8, 3, 8) & 0x04, 0x04);

    let packed = pack_voxel_hit(&data, 7, 3, 9, 2).expect("pack hit");
    let hit = unpack_voxel_hit(&data, packed).expect("unpack hit");
    assert_eq!((hit.x, hit.y, hit.z, hit.face_code), (7, 3, 9, 2));

    let clone = data.clone_data().expect("clone voxel data");
    assert_eq!(clone.solid_cell_count(), data.solid_cell_count());

    let mass = compute_voxel_mass(&data, 1.0).expect("compute voxel mass");
    assert!(mass.mass > 0.0);
    let aabb = compute_voxel_aabb(&data, Transform::IDENTITY).expect("compute voxel aabb");
    assert!((aabb.upper_bound.y - 0.4).abs() < 1e-4);

    let ray = ray_cast_voxel(
        &data,
        RayCastInput::new([0.8, 1.0, 0.8], [0.0, -2.0, 0.0]).expect("ray input"),
    )
    .expect("ray cast");
    assert!(ray.hit);
    assert!((ray.point.y - 0.4).abs() < 1e-3);

    // Solid interior ray reports fraction == 0.0.
    let inside = ray_cast_voxel(
        &data,
        RayCastInput::new([0.8, 0.2, 0.8], [0.0, 1.0, 0.0]).expect("interior ray input"),
    )
    .expect("interior ray");
    assert!(inside.hit);
    assert_eq!(inside.fraction, 0.0);

    let proxy = ShapeProxy::new(vec![Vec3::new(0.8, 0.2, 0.8)], 0.05).expect("proxy");
    assert!(overlap_voxel(&data, Transform::IDENTITY, &proxy).expect("overlap"));

    let cast = shape_cast_voxel(
        &data,
        ShapeCastInput::new(proxy, [0.0, 0.5, 0.0]).expect("cast input"),
    )
    .expect("shape cast");
    assert!(cast.hit);
    assert_eq!(cast.fraction, 0.0);

    // Attach to static + dynamic bodies and mutate live with copy-on-write & mass update.
    let mut world = foundation
        .create_world(
            foundation
                .world_def_builder()
                .gravity(Vec3::new(0.0, -9.81, 0.0))
                .build()
                .expect("world def"),
        )
        .expect("world");

    let ground = world.create_body(foundation.body_def()).expect("ground");
    let ground_shape = world
        .create_voxel_shape(ground, &foundation.shape_def(), data)
        .expect("voxel ground shape");
    assert_eq!(
        world.shape_type(ground_shape).expect("shape type"),
        ShapeType::Voxel
    );
    assert_eq!(
        world
            .shape_voxel_data(ground_shape)
            .expect("shape voxel data")
            .solid_cell_count(),
        16 * 4 * 16
    );

    let crate_body = world
        .create_body(
            foundation
                .body_def_builder()
                .body_type(BodyType::Dynamic)
                .position(Pos::new(0.8, 0.9, 0.8))
                .build()
                .expect("crate body def"),
        )
        .expect("crate body");
    world
        .create_hull_shape(
            crate_body,
            &foundation.shape_def_builder().density(1.0).build().expect("sd"),
            &BoxHull::cube(0.15).expect("box"),
        )
        .expect("crate shape");

    for _ in 0..90 {
        world.step(1.0 / 60.0, 4).expect("step");
    }
    let y = world.body_position(crate_body).expect("pos").y;
    assert!(y > 0.45 && y < 0.70, "expected crate resting on voxel floor, got y={y}");

    // Dynamic voxel body with live edit updating mass.
    let mut dyn_vox = VoxelData::new(&VoxelDef::new(8, 8, 8, 0.1)).expect("dyn vox");
    dyn_vox.fill_box([0, 0, 0], [4, 4, 4], true).expect("fill");
    let dyn_body = world
        .create_body(
            foundation
                .body_def_builder()
                .body_type(BodyType::Dynamic)
                .position(Pos::new(1.2, 1.2, 1.2))
                .build()
                .expect("dyn body def"),
        )
        .expect("dyn body");
    let dyn_shape = world
        .create_voxel_shape(
            dyn_body,
            &foundation.shape_def_builder().density(2.0).build().expect("sd"),
            dyn_vox,
        )
        .expect("dyn voxel shape");
    let m_before = world.body_mass(dyn_body).expect("mass before");
    let applied = world
        .set_voxel_cells(dyn_shape, &[VoxelEdit::new(0, 0, 0, false, 0)], true)
        .expect("set voxel cells");
    assert!(applied);
    let m_after = world.body_mass(dyn_body).expect("mass after");
    assert!(m_after < m_before);

    // Reject overflowing initial brick capacity and invalid transforms.
    assert!(
        VoxelData::new(&VoxelDef::new(8, 8, 8, 0.1).with_initial_brick_capacity(i32::MAX)).is_err()
    );
    let shape_vox = world.shape_voxel_data(ground_shape).expect("shape voxel data");
    assert!(
        shape_vox
            .compute_aabb(Transform::new(
                Vec3::new(f32::NAN, 0.0, 0.0),
                boxddd::Quat::IDENTITY,
            ))
            .is_err()
    );
    assert!(shape_vox.compute_aabb(Transform::IDENTITY).is_ok());

    // Worker pool resize check ([OPT-B]).
    world.set_worker_count(2).expect("set worker count");
    assert_eq!(world.worker_count().expect("worker count"), 2);

    // Refcounted share() avoids deep copies and detaches copy-on-write on mutation.
    let mut cached = VoxelData::new(&VoxelDef::new(8, 8, 8, 0.1)).expect("cached");
    cached.fill_box([0, 0, 0], [4, 4, 4], true).expect("fill cached");
    assert!(!cached.is_shared());
    let mut shared = cached.share().expect("share");
    assert!(cached.is_shared() && shared.is_shared());
    shared.set_cells(&[VoxelEdit::new(0, 0, 0, false, 0)]).expect("detach on set_cells");
    assert!(!cached.is_shared() && !shared.is_shared());
    assert_eq!(cached.solid_cell_count(), 64);
    assert_eq!(shared.solid_cell_count(), 63);
    let shape_handle = cached.share().expect("share for shape");
    let body = world.create_body(foundation.body_def()).expect("shared body");
    let shape = world
        .create_voxel_shape(body, &foundation.shape_def(), shape_handle)
        .expect("shared shape");
    assert!(cached.is_shared());
    assert!(world.set_voxel_cells(shape, &[VoxelEdit::new(1, 0, 0, false, 0)], false).expect("cow edit"));
    assert_eq!(cached.solid_cell_count(), 64);
    assert_eq!(world.shape_voxel_data(shape).expect("data").solid_cell_count(), 63);
    assert!(!cached.is_shared());

    // Batch fill_boxes matches per-box fill_box and COW-detaches once.
    let boxes = [
        VoxelBox::new([0, 0, 0], [8, 4, 8], true),
        VoxelBox::new([2, 1, 2], [6, 3, 6], false),
        VoxelBox::new([-1, 0, 0], [0, 4, 8], true),
    ];
    let mut batch = VoxelData::new(&VoxelDef::new(8, 8, 8, 0.1)).expect("batch");
    batch.fill_boxes(&boxes).expect("fill_boxes");
    let mut seq = VoxelData::new(&VoxelDef::new(8, 8, 8, 0.1)).expect("seq");
    for b in boxes {
        seq.fill_box([b.x0 as i32, b.y0 as i32, b.z0 as i32], [b.x1 as i32, b.y1 as i32, b.z1 as i32], b.solid != 0)
            .expect("fill_box");
    }
    assert_eq!(batch.solid_cell_count(), seq.solid_cell_count());
    assert_eq!(batch.local_aabb(), seq.local_aabb());
    let mut batch_shared = batch.share().expect("share batch");
    batch_shared
        .fill_boxes(&[VoxelBox::new([0, 0, 0], [2, 2, 2], false)])
        .expect("cow fill_boxes");
    assert!(!batch.is_shared() && !batch_shared.is_shared());
    assert_eq!(batch.solid_cell_count(), seq.solid_cell_count());
    assert_eq!(batch_shared.solid_cell_count(), seq.solid_cell_count() - 8);
}
